//! Pictures in the editor: Insert > Image... (the file dialog answered
//! directly, as the other dialog tests do), files dropped on the canvas,
//! resizing by a corner handle (aspect kept, Shift frees it), the
//! inspector's aspect lock and "Original size", and pasting a bitmap or
//! picture file paths (clipboard events fed directly: tests have no
//! clipboard).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use kdraft_board::geom::Point;
use kdraft_doc::{GraphicShape, Item};
use kdraft_engine::Session;
use kdraft_ui::dialogs::DialogKind;
use kdraft_ui::App;

fn images() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/images")
}

/// A board document in `dir` (saved as `d.kdraft` when `saved`), the test
/// pictures copied to `dir/art`.
fn harness(dir: &Path, saved: bool) -> Harness<'static, App> {
    let art = dir.join("art");
    std::fs::create_dir_all(&art).unwrap();
    for f in std::fs::read_dir(images()).unwrap().flatten() {
        std::fs::copy(f.path(), art.join(f.file_name())).unwrap();
    }
    let board = dir.join("b.kicad_pcb");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        &board,
    )
    .unwrap();
    let mut s =
        Session::new_for_board(&board, saved.then(|| dir.join("d.kdraft")).as_deref()).unwrap();
    if saved {
        s.save(Some(&dir.join("d.kdraft"))).unwrap();
    }
    let ctx = egui::Context::default();
    let mut h = Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1000.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(&ctx, s, false));
    h.run_steps(3);
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    h
}

fn screen(app: &App, p: Point) -> egui::Pos2 {
    let s = app.camera.to_screen(p);
    let o = app.canvas_origin;
    egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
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

fn drag(h: &mut Harness<'_, App>, a: Point, b: Point, shift: bool) {
    let (from, to) = (screen(h.state(), a), screen(h.state(), b));
    let mods = if shift {
        egui::Modifiers::SHIFT
    } else {
        egui::Modifiers::NONE
    };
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

/// Pictures on the current page: (path, top-left, width, height, lock).
fn pictures(a: &App) -> Vec<(String, Point, f64, f64, bool)> {
    a.s.current_page()
        .unwrap()
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Graphic(g) => match &g.shape {
                GraphicShape::Image {
                    path,
                    at,
                    width,
                    height,
                    keep_aspect,
                } => Some((path.clone(), *at, *width, *height, *keep_aspect)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// A file dropped from the file manager.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn centre(p: &(String, Point, f64, f64, bool)) -> Point {
    Point::new(p.1.x + p.2 / 2.0, p.1.y + p.3 / 2.0)
}

#[test]
fn insert_image_places_at_the_click() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), true);
    let e = h.state().entry("app.insert_image").unwrap();
    assert!(h.state().enabled(&e));
    // The menu entry asks for a file (the prompt stands in for the native
    // dialog in tests); the answer starts the place tool.
    h.state_mut().run_id("app.insert_image");
    h.run_steps(2);
    assert!(h.state().prompt.is_some());
    h.state_mut().prompt = None;
    h.state_mut()
        .dialog_done(DialogKind::ImageFile, t.path().join("art/photo.jpg"));
    h.run_steps(2);
    assert_eq!(h.state().tool.kind, kdraft_ui::tools::ToolKind::Image);
    let at = Point::new(150.0, 120.0);
    let p = screen(h.state(), at);
    click(&mut h, p);
    let pics = pictures(h.state());
    assert_eq!(pics.len(), 1);
    assert_eq!(pics[0].0, "art/photo.jpg");
    // 64 x 32 px at 150 dpi.
    assert!((pics[0].2 - 64.0 * 25.4 / 150.0).abs() < 1e-6);
    let c = centre(&pics[0]);
    assert!(c.dist(at) < 1.0, "{c:?}");
    assert_eq!(h.state().s.selection.items.len(), 1);
    assert!(h.state().tool.kind.is_select());
    // The items list names it after the file.
    h.get_by_label("Image photo.jpg");
}

#[test]
fn dropped_files_are_placed_side_by_side() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), true);
    let at = Point::new(150.0, 120.0);
    let p = screen(h.state(), at);
    h.hover_at(p);
    h.step();
    for f in ["art/halves.png", "art/shapes.svg"] {
        h.input_mut()
            .dropped_files
            .push(Arc::new(Dropped(t.path().join(f))));
    }
    h.run_steps(3);
    let pics = pictures(h.state());
    assert_eq!(pics.len(), 2, "{pics:?}");
    assert_eq!(pics[0].0, "art/halves.png");
    assert_eq!(pics[1].0, "art/shapes.svg");
    // Side by side with a gap, centred together on the drop point.
    assert!(pics[1].1.x > pics[0].1.x + pics[0].2);
    let mid = (pics[0].1.x + pics[1].1.x + pics[1].2) / 2.0;
    assert!((mid - at.x).abs() < 1.0, "{mid}");
    assert_eq!(h.state().s.selection.items.len(), 2);
    // One undo step for the drop.
    assert!(h.state_mut().s.undo().is_some());
    assert!(pictures(h.state()).is_empty());
}

#[test]
fn corner_handle_resizes_and_the_inspector_locks_and_restores() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), true);
    let f = t.path().join("art/plain.png");
    assert!(h.state_mut().cmd(
        "item.add_image",
        serde_json::json!({ "path": f.to_string_lossy(), "at": [150.0, 120.0] }),
    ));
    h.run_steps(3);
    let p0 = pictures(h.state())[0].clone();
    // 96 x 48 px at 96 dpi: 25.4 x 12.7 mm. Drag the bottom-right corner
    // 25.4 mm right: the height follows (aspect locked).
    let br = Point::new(p0.1.x + p0.2, p0.1.y + p0.3);
    drag(&mut h, br, Point::new(br.x + 25.4, br.y + 2.0), false);
    let p1 = pictures(h.state())[0].clone();
    assert!(
        (p1.2 - 50.8).abs() < 0.6 && (p1.3 - 25.4).abs() < 0.6,
        "{p1:?}"
    );
    assert!(
        (p1.1.x - p0.1.x).abs() < 1e-6 && (p1.1.y - p0.1.y).abs() < 1e-6,
        "top-left stays"
    );
    assert_eq!(h.state().s.undo_title(), Some("Bottom-right corner"));
    // Shift frees it.
    let br = Point::new(p1.1.x + p1.2, p1.1.y + p1.3);
    drag(&mut h, br, Point::new(br.x, br.y + 10.0), true);
    let p2 = pictures(h.state())[0].clone();
    assert!(
        (p2.2 - p1.2).abs() < 0.6 && (p2.3 - p1.3 - 10.0).abs() < 0.6,
        "{p2:?}"
    );
    // Inspector: the lock, then "Original size".
    h.run_steps(2);
    h.get_by_label("Image");
    h.get_by_label("Aspect ratio locked (Shift while dragging a corner frees it)")
        .click();
    h.run_steps(3);
    assert!(!pictures(h.state())[0].4);
    h.get_by_label("Original size").click();
    h.run_steps(3);
    let p3 = pictures(h.state())[0].clone();
    assert!(
        (p3.2 - 25.4).abs() < 1e-6 && (p3.3 - 12.7).abs() < 1e-6,
        "{p3:?}"
    );
    // The pixel line.
    h.get_by_label("PNG, 96 x 48 px, no density (96 dpi assumed)");
}

fn bitmap() -> Arc<egui::ColorImage> {
    Arc::new(egui::ColorImage::new(
        [8, 4],
        vec![egui::Color32::from_rgb(200, 30, 30); 32],
    ))
}

#[test]
fn pasted_bitmaps_are_written_once_and_placed() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), true);
    let at = Point::new(120.0, 100.0);
    let p = screen(h.state(), at);
    h.hover_at(p);
    h.step();
    h.event(egui::Event::PasteImage(bitmap()));
    h.run_steps(3);
    let pics = pictures(h.state());
    assert_eq!(pics.len(), 1);
    assert!(pics[0].0.starts_with("d_images/pasted-"), "{}", pics[0].0);
    assert!(centre(&pics[0]).dist(at) < 1.0);
    // 8 x 4 px at 96 dpi.
    assert!((pics[0].2 - 8.0 * 25.4 / 96.0).abs() < 1e-6);
    // The same picture again: a second item, the same file.
    h.event(egui::Event::PasteImage(bitmap()));
    h.run_steps(3);
    let pics = pictures(h.state());
    assert_eq!(pics.len(), 2);
    assert_eq!(pics[0].0, pics[1].0);
    assert_eq!(
        std::fs::read_dir(t.path().join("d_images"))
            .unwrap()
            .count(),
        1
    );
    // One undo step each.
    assert!(h.state_mut().s.undo().is_some());
    assert_eq!(pictures(h.state()).len(), 1);
    // Pasted text naming a picture file places that file.
    let f = t.path().join("art/halves.png");
    h.event(egui::Event::Paste(f.to_string_lossy().into_owned()));
    h.run_steps(3);
    assert_eq!(pictures(h.state()).len(), 2);
    assert_eq!(pictures(h.state())[1].0, "art/halves.png");
    // Text that is not a picture path places nothing.
    h.event(egui::Event::Paste("hello".into()));
    h.run_steps(3);
    assert_eq!(pictures(h.state()).len(), 2);
}

#[test]
fn paste_in_an_unsaved_document_asks_to_save_first() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), false);
    assert!(h.state().s.doc_path().is_none());
    h.event(egui::Event::PasteImage(bitmap()));
    h.run_steps(3);
    assert!(pictures(h.state()).is_empty());
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.text.contains("save the document first")),
        "no message"
    );
    // Nothing written anywhere near.
    assert!(!t.path().join("d_images").exists());
}

#[test]
fn a_text_field_keeps_its_paste() {
    let t = tempfile::tempdir().unwrap();
    let mut h = harness(t.path(), true);
    h.get_by_label("Page title").click();
    h.run_steps(2);
    h.event(egui::Event::Paste("Pasted title".into()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(pictures(h.state()).is_empty());
    let title = h
        .state()
        .s
        .current_page()
        .unwrap()
        .title
        .clone()
        .unwrap_or_default();
    assert!(title.contains("Pasted title"), "{title}");
}

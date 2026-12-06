//! Placed pictures: `item.add_image` / `item.set_image` with undo, the
//! default size from the file's density, fitting to the drawing area,
//! stored paths, a missing file (placeholder, warning, check finding), a
//! changed file, Save as to another folder, and pasted bitmaps.

use std::path::{Path, PathBuf};

use kdraft_doc::{GraphicShape, Id, Item};
use serde_json::json;

use crate::{Registry, Session};

fn images() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/images")
}

/// A board document saved in `dir` (as `d.kdraft`), with the test
/// pictures copied to `dir/art`.
fn session(dir: &Path) -> Session {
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
    let mut s = Session::new_for_board(&board, Some(&dir.join("d.kdraft"))).unwrap();
    s.save(Some(&dir.join("d.kdraft"))).unwrap();
    s
}

fn shape(s: &Session, id: &str) -> GraphicShape {
    match s.find_item(&Id(id.into())).map(|(_, i)| i.clone()) {
        Some(Item::Graphic(g)) => g.shape,
        o => panic!("{o:?}"),
    }
}

fn size(s: &Session, id: &str) -> (f64, f64) {
    match shape(s, id) {
        GraphicShape::Image { width, height, .. } => (width, height),
        o => panic!("{o:?}"),
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn add_image_sizes_paths_and_undo() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path());
    let r = Registry::new();
    let file = t.path().join("art/halves.png");
    let o = r
        .execute(
            &mut s,
            "item.add_image",
            json!({ "path": file.to_string_lossy(), "at": [100.0, 50.0] }),
        )
        .unwrap();
    let id = o.created[0].clone();
    // 40 x 20 px at 200 dpi; centred on the point; path relative.
    match shape(&s, &id) {
        GraphicShape::Image {
            at,
            path,
            width,
            height,
            keep_aspect,
        } => {
            assert_eq!(path, "art/halves.png");
            assert!((width - 5.08).abs() < 1e-3 && (height - 2.54).abs() < 1e-3);
            assert!((at.x + width / 2.0 - 100.0).abs() < 1e-9);
            assert!(keep_aspect);
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(s.selection.items, vec![Id(id.clone())]);
    // A path relative to the document's folder works too; width alone
    // keeps the aspect ratio.
    let o = r
        .execute(
            &mut s,
            "item.add_image",
            json!({ "path": "art/photo.jpg", "width": 64.0 }),
        )
        .unwrap();
    let j = o.created[0].clone();
    assert!(close(size(&s, &j).0, 64.0) && close(size(&s, &j).1, 32.0));
    // Unreadable files are refused.
    assert!(r
        .execute(&mut s, "item.add_image", json!({ "path": "art/none.png" }))
        .is_err());
    // Undo removes the picture.
    assert!(s.undo().is_some());
    assert!(s.find_item(&Id(j)).is_none());
}

#[test]
fn a_large_picture_is_fitted_to_the_drawing_area() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path());
    // 3000 x 1500 px, no density: 793.75 x 396.9 mm at 96 dpi.
    let mut pm = tiny_skia::Pixmap::new(3000, 1500).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(10, 20, 30, 255));
    std::fs::write(t.path().join("big.png"), pm.encode_png().unwrap()).unwrap();
    let o = Registry::new()
        .execute(&mut s, "item.add_image", json!({ "path": "big.png" }))
        .unwrap();
    let id = o.created[0].clone();
    let (w, h) = size(&s, &id);
    let area = s.drawing_area(0).unwrap();
    assert!(
        w <= area.width() + 1e-6 && h <= area.height() + 1e-6,
        "{w} {h} {area:?}"
    );
    assert!(close(w / h, 2.0));
    assert!(close(w, area.width()) || close(h, area.height()));
    // Several large pictures: the row with its gaps fits too (it stuck
    // out by the gaps).
    s.undo();
    let o = Registry::new()
        .execute(
            &mut s,
            "item.add_image",
            json!({ "paths": ["big.png", "big.png", "big.png"] }),
        )
        .unwrap();
    assert_eq!(o.created.len(), 3);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for id in &o.created {
        let GraphicShape::Image { at, width, .. } = shape(&s, id) else {
            panic!("an image")
        };
        lo = lo.min(at.x);
        hi = hi.max(at.x + width);
    }
    assert!(
        lo >= area.min.x - 1e-6 && hi <= area.max.x + 1e-6,
        "{lo}..{hi} in {area:?}"
    );
    assert!(close(hi - lo, area.width()));
}

#[test]
fn set_image_resizes_replaces_and_returns_to_the_original_size() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path());
    let r = Registry::new();
    let o = r
        .execute(
            &mut s,
            "item.add_image",
            json!({ "path": "art/plain.png", "at": [100.0, 100.0] }),
        )
        .unwrap();
    let id = o.created[0].clone();
    assert!(close(size(&s, &id).0, 25.4) && close(size(&s, &id).1, 12.7));
    // Locked: the height follows.
    r.execute(
        &mut s,
        "item.set_image",
        json!({ "ids": [id], "width": 50.8 }),
    )
    .unwrap();
    assert!(close(size(&s, &id).1, 25.4));
    // Free: only the width changes.
    r.execute(
        &mut s,
        "item.set_image",
        json!({ "ids": [id], "keep_aspect": false, "width": 10.0 }),
    )
    .unwrap();
    assert_eq!(size(&s, &id), (10.0, 25.4));
    // Original size, then a new file (the width stays, height follows
    // the new aspect ratio once locked again).
    r.execute(
        &mut s,
        "item.set_image",
        json!({ "ids": [id], "original": true }),
    )
    .unwrap();
    assert!(close(size(&s, &id).0, 25.4) && close(size(&s, &id).1, 12.7));
    r.execute(
        &mut s,
        "item.set_image",
        json!({ "ids": [id], "keep_aspect": true, "path": "art/frame.gif" }),
    )
    .unwrap();
    assert!(close(size(&s, &id).0, 25.4) && close(size(&s, &id).1, 25.4));
    match shape(&s, &id) {
        GraphicShape::Image { path, .. } => assert_eq!(path, "art/frame.gif"),
        o => panic!("{o:?}"),
    }
    // Centre.
    r.execute(
        &mut s,
        "item.set_image",
        json!({ "ids": [id], "at": [50.0, 60.0] }),
    )
    .unwrap();
    match shape(&s, &id) {
        GraphicShape::Image { at, width, .. } => assert!(close(at.x + width / 2.0, 50.0)),
        o => panic!("{o:?}"),
    }
    // Each step is one undo step.
    for _ in 0..5 {
        assert!(s.undo().is_some());
    }
    assert!(close(size(&s, &id).0, 25.4) && close(size(&s, &id).1, 12.7));
    // Not a picture.
    let first = s.doc().pages[0].items[0].id().unwrap().0.clone();
    assert!(r
        .execute(
            &mut s,
            "item.set_image",
            json!({ "ids": [first], "width": 3.0 })
        )
        .is_err());
}

#[test]
fn a_missing_file_draws_a_placeholder_and_is_reported() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path());
    let r = Registry::new();
    let o = r
        .execute(
            &mut s,
            "item.add_image",
            json!({ "path": "art/halves.png" }),
        )
        .unwrap();
    let id = o.created[0].clone();
    let it = s.find_item(&Id(id.clone())).unwrap().1.clone();
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let (items, w) = inputs.render_item(&it);
    assert!(w.is_empty(), "{w:?}");
    assert!(matches!(&items[0], kdraft_render::dl::Item::Image(_)));
    // Gone from disk: a frame with a cross and the name, a warning, a
    // check finding.
    std::fs::remove_file(t.path().join("art/halves.png")).unwrap();
    let (items, w) = inputs.render_item(&it);
    assert!(w.iter().any(|x| x.contains("not found")), "{w:?}");
    assert!(kdraft_render::dl::texts(&items)
        .iter()
        .any(|t| t.text == "halves.png"));
    let rep = crate::check::check(&mut s);
    assert!(rep
        .findings
        .iter()
        .any(|f| f.code == "image-file" && f.item.as_deref() == Some(id.as_str())));
    // Back on disk with other content: read again.
    std::fs::copy(images().join("plain.png"), t.path().join("art/halves.png")).unwrap();
    let (items, w) = inputs.render_item(&it);
    assert!(w.is_empty(), "{w:?}");
    match &items[0] {
        kdraft_render::dl::Item::Image(i) => assert_eq!((i.width, i.height), (96, 48)),
        o => panic!("{o:?}"),
    }
    assert!(!crate::check::check(&mut s)
        .findings
        .iter()
        .any(|f| f.code == "image-file"));
}

#[test]
fn save_as_elsewhere_keeps_the_links() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path());
    let r = Registry::new();
    let o = r
        .execute(
            &mut s,
            "item.add_image",
            json!({ "path": "art/halves.png" }),
        )
        .unwrap();
    let id = o.created[0].clone();
    let sub = t.path().join("out/deeper");
    std::fs::create_dir_all(&sub).unwrap();
    s.save(Some(&sub.join("e.kdraft"))).unwrap();
    match shape(&s, &id) {
        GraphicShape::Image { path, .. } => assert_eq!(path, "../../art/halves.png"),
        o => panic!("{o:?}"),
    }
    assert!(s.pictures.get("../../art/halves.png").is_ok());
    // The saved file reads back with the same link.
    let back = kdraft_doc::Document::parse(&std::fs::read_to_string(sub.join("e.kdraft")).unwrap())
        .unwrap();
    assert_eq!(&back, s.doc());
}

#[test]
fn pasted_pictures_are_written_once_next_to_the_document() {
    let t = tempfile::tempdir().unwrap();
    let doc = t.path().join("Plan.kdraft");
    let px: Vec<u8> = [255u8, 0, 0, 255].repeat(6);
    let a = crate::commands_image::store_pasted(Some(&doc), 3, 2, px.clone()).unwrap();
    let b = crate::commands_image::store_pasted(Some(&doc), 3, 2, px).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.parent().unwrap(), t.path().join("Plan_images"));
    assert_eq!(
        std::fs::read_dir(t.path().join("Plan_images"))
            .unwrap()
            .count(),
        1
    );
    let pic = kdraft_render::picture::load(std::fs::read(&a).unwrap(), None).unwrap();
    assert!(pic.describe().starts_with("PNG, 3 x 2"));
    // Other pixels, other file.
    let c = crate::commands_image::store_pasted(Some(&doc), 2, 3, [0u8, 0, 255, 255].repeat(6))
        .unwrap();
    assert_ne!(a, c);
    // A document never saved: refused with a reason.
    let e = crate::commands_image::store_pasted(None, 1, 1, vec![0, 0, 0, 255]).unwrap_err();
    assert!(e.to_string().contains("save the document first"), "{e}");
}

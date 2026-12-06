//! Placed pictures: reading kdraft's own test pictures
//! (`fixtures/images`, made by `scripts/make-test-images.py`), their
//! natural sizes, and how PNG, JPEG, GIF, WebP and SVG come out in the
//! raster, PDF and SVG back ends.

use std::path::PathBuf;
use std::sync::Arc;

use kdraft_board::geom::{BBox, Point};
use kdraft_render::dl::{DocList, Item, PageList};
use kdraft_render::picture::{self, Picture, Pictures};
use kdraft_render::raster::{self, Target};
use kdraft_render::Fonts;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/images")
}

fn load(name: &str) -> Arc<Picture> {
    Pictures::new(Some(dir())).get(name).unwrap()
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> BBox {
    BBox {
        min: Point::new(x, y),
        max: Point::new(x + w, y + h),
    }
}

/// Renders `items` over a 100 x 50 mm area at 10 px/mm on white.
fn pixels(items: &[Item]) -> tiny_skia::Pixmap {
    raster::render(
        items,
        &Target {
            region: rect(0.0, 0.0, 100.0, 50.0),
            px_per_mm: 10.0,
            background: Some(kdraft_render::dl::Color::WHITE),
        },
        &Fonts::load().unwrap(),
    )
    .unwrap()
}

fn px(p: &tiny_skia::Pixmap, x_mm: f64, y_mm: f64) -> [u8; 3] {
    let c = p
        .pixel((x_mm * 10.0) as u32, (y_mm * 10.0) as u32)
        .unwrap()
        .demultiply();
    [c.red(), c.green(), c.blue()]
}

fn near(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

/// (paths, texts, pictures), through groups.
fn kinds(items: &[Item]) -> (usize, usize, usize) {
    let mut c = (0, 0, 0);
    for it in items {
        match it {
            Item::Path(_) => c.0 += 1,
            Item::Text(_) => c.1 += 1,
            Item::Image(_) => c.2 += 1,
            Item::Group(g) => {
                let s = kinds(&g.items);
                c = (c.0 + s.0, c.1 + s.1, c.2 + s.2);
            }
        }
    }
    c
}

fn page(items: Vec<Item>) -> DocList {
    DocList {
        title: "t".into(),
        pages: vec![PageList {
            width: 100.0,
            height: 50.0,
            title: "p".into(),
            items,
        }],
    }
}

#[test]
fn natural_sizes_from_the_file_density() {
    // 40 x 20 px at 200 dpi.
    let (w, h) = load("halves.png").natural_mm();
    assert!(
        (w - 5.08).abs() < 0.01 && (h - 2.54).abs() < 0.01,
        "{w} {h}"
    );
    // No density: 96 per inch.
    let (w, h) = load("plain.png").natural_mm();
    assert!(
        (w - 25.4).abs() < 0.01 && (h - 12.7).abs() < 0.01,
        "{w} {h}"
    );
    // JFIF 150 dpi.
    let p = load("photo.jpg");
    let (w, h) = p.natural_mm();
    assert!((w - 64.0 * 25.4 / 150.0).abs() < 0.01, "{w} {h}");
    assert!(
        p.describe().starts_with("JPEG, 64 x 32 px, 150 dpi"),
        "{}",
        p.describe()
    );
    // SVG: width/height in mm.
    let s = load("shapes.svg");
    let (w, h) = s.natural_mm();
    assert!(
        (w - 40.0).abs() < 0.01 && (h - 20.0).abs() < 0.01,
        "{w} {h}"
    );
    assert!(s.is_vector() && s.describe().contains("vector"));
    assert!(s.notes.is_empty(), "{:?}", s.notes);
    // GIF (first frame) and WebP.
    assert!(load("frame.gif").describe().starts_with("GIF, 16 x 16"));
    assert!(load("tile.webp").describe().starts_with("WebP, 16 x 16"));
}

#[test]
fn raster_pictures_land_at_their_place() {
    let items: Vec<Item> = [
        ("halves.png", rect(0.0, 0.0, 40.0, 20.0)),
        ("photo.jpg", rect(50.0, 0.0, 40.0, 20.0)),
        ("frame.gif", rect(0.0, 30.0, 10.0, 10.0)),
        ("tile.webp", rect(20.0, 30.0, 10.0, 10.0)),
    ]
    .iter()
    .flat_map(|(f, r)| load(f).draw(*r))
    .collect();
    let p = pixels(&items);
    assert!(
        near(px(&p, 10.0, 10.0), [255, 0, 0], 2),
        "{:?}",
        px(&p, 10.0, 10.0)
    );
    assert!(near(px(&p, 30.0, 10.0), [0, 0, 255], 2));
    assert!(
        near(px(&p, 60.0, 10.0), [0, 160, 0], 12),
        "{:?}",
        px(&p, 60.0, 10.0)
    );
    assert!(near(px(&p, 80.0, 10.0), [255, 255, 255], 12));
    assert!(near(px(&p, 5.0, 35.0), [255, 0, 0], 2));
    assert!(near(px(&p, 25.0, 35.0), [0, 200, 0], 2));
    // Outside: paper.
    assert_eq!(px(&p, 45.0, 10.0), [255, 255, 255]);
}

#[test]
fn svg_shapes_are_vectors_everywhere() {
    let s = load("shapes.svg");
    let items = s.draw(rect(0.0, 0.0, 80.0, 40.0));
    // Paths only (the text became outlines), no pictures.
    let (paths, texts, images) = kinds(&items);
    assert!(paths >= 3 && texts == 0, "{paths} {texts}");
    assert_eq!(images, 0);
    // Scaled 2x: the red square spans 4..36 mm, the ring is at x 60 mm.
    let p = pixels(&items);
    assert!(near(px(&p, 20.0, 20.0), [255, 0, 0], 2));
    assert!(
        near(px(&p, 60.0, 8.0), [0, 0, 255], 30),
        "{:?}",
        px(&p, 60.0, 8.0)
    );
    assert_eq!(px(&p, 60.0, 20.0), [255, 255, 255]);
    // PDF: no image object; SVG: paths, no <image>.
    let fonts = Fonts::load().unwrap();
    let pdf = kdraft_render::pdf::write_pdf(&page(items.clone()), &fonts).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(!text.contains("/Subtype/Image"), "an image in the PDF");
    let svg = kdraft_render::svg_out::page_svg(&page(items).pages[0], &fonts);
    assert!(svg.contains("<path") && !svg.contains("<image"));
}

#[test]
fn jpeg_stays_jpeg_in_pdf_and_svg() {
    let items = load("photo.jpg").draw(rect(10.0, 10.0, 40.0, 20.0));
    let fonts = Fonts::load().unwrap();
    let pdf = kdraft_render::pdf::write_pdf(&page(items.clone()), &fonts).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/DCTDecode"), "JPEG re-encoded");
    // The JPEG's bytes are in the PDF as they are.
    let jpg = std::fs::read(dir().join("photo.jpg")).unwrap();
    assert!(pdf.windows(jpg.len()).any(|w| w == jpg.as_slice()));
    let svg = kdraft_render::svg_out::page_svg(&page(items).pages[0], &fonts);
    assert!(svg.contains("data:image/jpeg;base64,"));
    // PNG stays lossless (Flate), as a PNG in SVG.
    let items = load("halves.png").draw(rect(10.0, 10.0, 40.0, 20.0));
    let svg = kdraft_render::svg_out::page_svg(&page(items).pages[0], &fonts);
    assert!(svg.contains("data:image/png;base64,"));
}

#[test]
fn svg_gradients_fall_back_to_a_picture_in_place() {
    let s = load("gradient.svg");
    assert!(
        s.notes.iter().any(|n| n.contains("gradients")),
        "{:?}",
        s.notes
    );
    let items = s.draw(rect(0.0, 0.0, 40.0, 20.0));
    let (paths, _, images) = kinds(&items);
    assert_eq!(images, 1, "the gradient square as a picture");
    assert!(paths >= 1, "the black square stays a path");
    let p = pixels(&items);
    // Gradient from red (left) to blue (right) over 2..18 mm.
    let l = px(&p, 3.0, 10.0);
    let r = px(&p, 17.0, 10.0);
    assert!(l[0] > 200 && l[2] < 60, "{l:?}");
    assert!(r[2] > 200 && r[0] < 60, "{r:?}");
    assert!(near(px(&p, 30.0, 10.0), [0, 0, 0], 2));
    // The PDF holds one picture (the gradient part) at about 300 dpi.
    let fonts = Fonts::load().unwrap();
    let pdf = kdraft_render::pdf::write_pdf(&page(items), &fonts).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert_eq!(text.matches("/Subtype/Image").count(), 1);
}

#[test]
fn svg_missing_font_is_reported_and_substituted() {
    let s = load("missing-font.svg");
    assert!(
        s.notes
            .iter()
            .any(|n| n.contains("Nonexistent Font Family") && n.contains("IBM Plex Sans")),
        "{:?}",
        s.notes
    );
    let items = s.draw(rect(0.0, 0.0, 40.0, 10.0));
    let (paths, ..) = kinds(&items);
    assert!(paths >= 1, "the text is drawn: {paths}");
    let p = pixels(&items);
    let dark = (0..400)
        .flat_map(|x| (0..100).map(move |y| (x, y)))
        .filter(|(x, y)| p.pixel(*x, *y).is_some_and(|c| c.demultiply().red() < 100))
        .count();
    assert!(dark > 50, "{dark} dark pixels");
}

#[test]
fn a_changed_file_is_read_again_and_a_missing_one_reported() {
    let t = tempfile::tempdir().unwrap();
    let f = t.path().join("p.png");
    std::fs::copy(dir().join("halves.png"), &f).unwrap();
    let store = Pictures::new(Some(t.path().to_path_buf()));
    assert!(store.get("p.png").unwrap().describe().contains("40 x 20"));
    // Same name, other picture (and size): read again.
    std::fs::copy(dir().join("plain.png"), &f).unwrap();
    assert!(store.get("p.png").unwrap().describe().contains("96 x 48"));
    std::fs::remove_file(&f).unwrap();
    assert!(store.get("p.png").unwrap_err().contains("not found"));
    std::fs::write(&f, b"not a picture").unwrap();
    assert!(store.get("p.png").unwrap_err().contains("not a PNG"));
}

#[test]
fn large_pictures_are_reduced_for_drawing() {
    // 6000 x 10 px: decoded at most 4096 px wide, the file kept whole.
    let mut pm = tiny_skia::Pixmap::new(6000, 10).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
    let png = pm.encode_png().unwrap();
    let p = picture::load(png.clone(), None).unwrap();
    match &p.kind {
        picture::Kind::Raster {
            pixels,
            width,
            data,
            ..
        } => {
            assert_eq!(*width, 6000);
            assert!(pixels.width <= picture::MAX_DECODED_SIDE);
            assert_eq!(data.len(), png.len());
        }
        picture::Kind::Svg { .. } => panic!(),
    }
}

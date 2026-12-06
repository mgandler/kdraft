//! Placed picture files: PNG, JPEG, GIF (first frame), WebP and SVG.
//!
//! Raster files keep their bytes (PDF and SVG output embed them as they
//! are; a JPEG stays a JPEG) and are decoded once for the raster back end,
//! reduced to at most [`MAX_DECODED_SIDE`] pixels a side.
//!
//! SVG files are parsed with usvg (text becomes outlines with the fonts of
//! the system, IBM Plex Sans when a family is missing) and converted to
//! display-list paths: solid fills and strokes stay vectors in every
//! output. What the display list cannot express (gradients, patterns,
//! clip paths, masks, filters, group opacity, blend modes, dash offsets,
//! nested SVG images) is rasterised with resvg at print resolution, in
//! its place in the drawing order, and reported in [`Picture::notes`].

use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::SystemTime;

use kdraft_board::geom::{Affine, BBox, Point};

use crate::dl::{
    Color, Fill, Group, HAlign, ImageItem, Item, LineCap, LineJoin, Path, PathItem, Pixels,
    RasterFormat, Stroke, TextRun, VAlign,
};

/// Decoded raster pictures are reduced to this many pixels a side.
pub const MAX_DECODED_SIDE: u32 = 4096;
/// Pixels per inch when a file states no density.
pub const DEFAULT_DPI: f64 = 96.0;
/// Resolution of rasterised SVG parts on paper, pixels per mm (300 dpi).
pub const FALLBACK_PX_PER_MM: f64 = 300.0 / 25.4;
/// Largest side of one rasterised SVG part, pixels.
pub const MAX_FALLBACK_SIDE: f64 = 4096.0;
/// Largest picture file read, bytes.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// File name extensions offered in file dialogs.
pub const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "svgz"];

/// Whether `p` has a picture file extension.
pub fn is_picture_file(p: &FsPath) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub enum Kind {
    Raster {
        format: RasterFormat,
        data: Arc<Vec<u8>>,
        width: u32,
        height: u32,
        /// Pixels per inch (x, y) stated by the file.
        dpi: Option<(f64, f64)>,
        pixels: Arc<Pixels>,
    },
    Svg {
        tree: Arc<usvg::Tree>,
    },
}

/// A picture file, read and decoded.
pub struct Picture {
    pub kind: Kind,
    /// What could not be drawn as stated (substituted fonts, rasterised
    /// SVG parts); shown as warnings where the picture is drawn.
    pub notes: Vec<String>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({})", self.describe())
    }
}

impl Picture {
    /// Size on paper at the file's own density (96 per inch when it states
    /// none; SVG user units at 96 per inch), mm.
    pub fn natural_mm(&self) -> (f64, f64) {
        match &self.kind {
            Kind::Raster {
                width, height, dpi, ..
            } => {
                let (dx, dy) = dpi.unwrap_or((DEFAULT_DPI, DEFAULT_DPI));
                (
                    f64::from(*width) * 25.4 / dx,
                    f64::from(*height) * 25.4 / dy,
                )
            }
            Kind::Svg { tree } => {
                let s = tree.size();
                (
                    f64::from(s.width()) * 25.4 / 96.0,
                    f64::from(s.height()) * 25.4 / 96.0,
                )
            }
        }
    }

    /// One line for the inspector: "PNG, 1200 x 800 px, 300 dpi" or
    /// "SVG (vector), 50 x 20 mm".
    pub fn describe(&self) -> String {
        match &self.kind {
            Kind::Raster {
                format,
                width,
                height,
                dpi,
                ..
            } => raster_info(*format, *width, *height, *dpi).describe,
            Kind::Svg { .. } => {
                let (w, h) = self.natural_mm();
                format!("SVG (vector), {w:.1} x {h:.1} mm")
            }
        }
    }

    pub fn is_vector(&self) -> bool {
        matches!(self.kind, Kind::Svg { .. })
    }

    /// The picture stretched into `rect` (sheet mm).
    pub fn draw(&self, rect: BBox) -> Vec<Item> {
        match &self.kind {
            Kind::Raster {
                format,
                data,
                width,
                height,
                pixels,
                ..
            } => vec![Item::Image(ImageItem {
                rect,
                data: Arc::clone(data),
                format: *format,
                width: *width,
                height: *height,
                pixels: Some(Arc::clone(pixels)),
            })],
            Kind::Svg { tree } => draw_svg(tree, rect),
        }
    }
}

/// What a picture file is, from its header (no pixels decoded).
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// Size at the file's density, mm (see [`Picture::natural_mm`]).
    pub natural_mm: (f64, f64),
    /// The inspector's line (see [`Picture::describe`]).
    pub describe: String,
    pub vector: bool,
}

fn raster_info(format: RasterFormat, w: u32, h: u32, dpi: Option<(f64, f64)>) -> Info {
    let (dx, dy) = dpi.unwrap_or((DEFAULT_DPI, DEFAULT_DPI));
    let d = match dpi {
        Some((x, y)) if (x - y).abs() < 0.5 => format!("{x:.0} dpi"),
        Some((x, y)) => format!("{x:.0} x {y:.0} dpi"),
        None => format!("no density ({DEFAULT_DPI:.0} dpi assumed)"),
    };
    Info {
        natural_mm: (f64::from(w) * 25.4 / dx, f64::from(h) * 25.4 / dy),
        describe: format!("{}, {w} x {h} px, {d}", format.name()),
        vector: false,
    }
}

/// Reads only what is needed for the size: the header of a raster file
/// (an SVG is parsed, which is quick).
pub fn probe(bytes: &[u8], dir: Option<&FsPath>) -> Result<Info, String> {
    match RasterFormat::sniff(bytes) {
        Some(RasterFormat::Png) => {
            let d = png::Decoder::new(std::io::Cursor::new(bytes));
            let r = d.read_info().map_err(|e| format!("PNG: {e}"))?;
            let i = r.info();
            let dpi = i.pixel_dims.and_then(|p| {
                (p.unit == png::Unit::Meter && p.xppu > 0 && p.yppu > 0)
                    .then(|| (f64::from(p.xppu) * 0.0254, f64::from(p.yppu) * 0.0254))
            });
            check_size(i.width, i.height)?;
            Ok(raster_info(RasterFormat::Png, i.width, i.height, dpi))
        }
        Some(RasterFormat::Jpeg) => {
            let mut d =
                zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(bytes));
            d.decode_headers().map_err(|e| format!("JPEG: {e:?}"))?;
            let i = d.info().ok_or_else(|| "JPEG: no header".to_string())?;
            let (w, h) = (u32::from(i.width), u32::from(i.height));
            check_size(w, h)?;
            Ok(raster_info(RasterFormat::Jpeg, w, h, jfif_dpi(bytes)))
        }
        Some(RasterFormat::Gif) => {
            let d = gif::DecodeOptions::new()
                .read_info(bytes)
                .map_err(|e| format!("GIF: {e}"))?;
            let (w, h) = (u32::from(d.width()), u32::from(d.height()));
            check_size(w, h)?;
            Ok(raster_info(RasterFormat::Gif, w, h, None))
        }
        Some(RasterFormat::Webp) => {
            let d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
                .map_err(|e| format!("WebP: {e}"))?;
            let (w, h) = d.dimensions();
            check_size(w, h)?;
            Ok(raster_info(RasterFormat::Webp, w, h, None))
        }
        None => {
            let p = load(bytes.to_vec(), dir)?;
            Ok(Info {
                natural_mm: p.natural_mm(),
                describe: p.describe(),
                vector: true,
            })
        }
    }
}

// ------------------------------------------------------------ loading

/// Reads a picture from its bytes; `dir` resolves files an SVG refers to.
pub fn load(bytes: Vec<u8>, dir: Option<&FsPath>) -> Result<Picture, String> {
    if let Some(format) = RasterFormat::sniff(&bytes) {
        return load_raster(format, bytes);
    }
    if looks_like_svg(&bytes) {
        return load_svg(&bytes, dir);
    }
    Err("not a PNG, JPEG, GIF, WebP or SVG file".into())
}

fn looks_like_svg(b: &[u8]) -> bool {
    if b.starts_with(&[0x1f, 0x8b]) {
        return true; // svgz
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
    head.contains("<svg")
}

fn load_raster(format: RasterFormat, bytes: Vec<u8>) -> Result<Picture, String> {
    let (pixels, w, h, dpi) = decode_full(format, &bytes)?;
    let pixels = reduce(pixels, MAX_DECODED_SIDE);
    Ok(Picture {
        kind: Kind::Raster {
            format,
            data: Arc::new(bytes),
            width: w,
            height: h,
            dpi,
            pixels: Arc::new(pixels),
        },
        notes: Vec::new(),
    })
}

/// Decodes raster bytes to premultiplied RGBA (full size).
pub fn decode_raster(format: RasterFormat, data: &[u8]) -> Result<Pixels, String> {
    decode_full(format, data).map(|(p, ..)| p)
}

type Decoded = (Pixels, u32, u32, Option<(f64, f64)>);

fn decode_full(format: RasterFormat, data: &[u8]) -> Result<Decoded, String> {
    match format {
        RasterFormat::Png => decode_png(data),
        RasterFormat::Jpeg => decode_jpeg(data),
        RasterFormat::Gif => decode_gif(data),
        RasterFormat::Webp => decode_webp(data),
    }
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("the picture has no pixels".into());
    }
    if u64::from(w) * u64::from(h) > 400_000_000 {
        return Err(format!("{w} x {h} pixels is too large"));
    }
    Ok(())
}

/// Straight RGBA (or RGB / gray with `channels`) to premultiplied RGBA.
fn premultiply(src: &[u8], channels: usize, gray: bool) -> Vec<u8> {
    let n = src.len() / channels;
    let mut out = Vec::with_capacity(n * 4);
    for px in src.chunks_exact(channels) {
        let (r, g, b, a) = match (channels, gray) {
            (1, _) => (px[0], px[0], px[0], 255),
            (2, _) => (px[0], px[0], px[0], px[1]),
            (3, _) => (px[0], px[1], px[2], 255),
            _ => (px[0], px[1], px[2], px[3]),
        };
        let m = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        out.extend_from_slice(&[m(r), m(g), m(b), a]);
    }
    out
}

fn decode_png(data: &[u8]) -> Result<Decoded, String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(data));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| format!("PNG: {e}"))?;
    let dpi = r.info().pixel_dims.and_then(|p| {
        (p.unit == png::Unit::Meter && p.xppu > 0 && p.yppu > 0)
            .then(|| (f64::from(p.xppu) * 0.0254, f64::from(p.yppu) * 0.0254))
    });
    let size = r
        .output_buffer_size()
        .ok_or_else(|| "PNG: too large".to_string())?;
    let mut buf = vec![0; size];
    let info = r.next_frame(&mut buf).map_err(|e| format!("PNG: {e}"))?;
    check_size(info.width, info.height)?;
    let ch = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("PNG: palette not expanded".into()),
    };
    let row = info.line_size;
    let mut px = Vec::with_capacity(info.width as usize * info.height as usize * ch);
    for y in 0..info.height as usize {
        px.extend_from_slice(&buf[y * row..y * row + info.width as usize * ch]);
    }
    Ok((
        Pixels {
            width: info.width,
            height: info.height,
            rgba: premultiply(&px, ch, ch < 3),
        },
        info.width,
        info.height,
        dpi,
    ))
}

fn decode_jpeg(data: &[u8]) -> Result<Decoded, String> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(65535)
        .set_max_height(65535);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), opts);
    d.decode_headers().map_err(|e| format!("JPEG: {e:?}"))?;
    let info = d.info().ok_or_else(|| "JPEG: no header".to_string())?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    check_size(w, h)?;
    let dpi = jfif_dpi(data);
    let px = d.decode().map_err(|e| format!("JPEG: {e:?}"))?;
    if px.len() < w as usize * h as usize * 4 {
        return Err("JPEG: short image data".into());
    }
    Ok((
        Pixels {
            width: w,
            height: h,
            rgba: premultiply(&px[..w as usize * h as usize * 4], 4, false),
        },
        w,
        h,
        dpi,
    ))
}

/// Density from a JFIF APP0 segment (units 1: per inch, 2: per cm).
fn jfif_dpi(d: &[u8]) -> Option<(f64, f64)> {
    let mut i = 2;
    while i + 4 <= d.len() && d[i] == 0xFF {
        let marker = d[i + 1];
        let len = usize::from(u16::from_be_bytes([d[i + 2], d[i + 3]]));
        let seg = d.get(i + 4..i + 2 + len)?;
        if marker == 0xE0 && seg.len() >= 12 && &seg[0..5] == b"JFIF\0" {
            let unit = seg[7];
            let x = f64::from(u16::from_be_bytes([seg[8], seg[9]]));
            let y = f64::from(u16::from_be_bytes([seg[10], seg[11]]));
            return match unit {
                1 if x > 1.0 && y > 1.0 => Some((x, y)),
                2 if x > 0.0 && y > 0.0 => Some((x * 2.54, y * 2.54)),
                _ => None,
            };
        }
        if marker == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

fn decode_gif(data: &[u8]) -> Result<Decoded, String> {
    let mut o = gif::DecodeOptions::new();
    o.set_color_output(gif::ColorOutput::RGBA);
    let mut d = o.read_info(data).map_err(|e| format!("GIF: {e}"))?;
    let (w, h) = (u32::from(d.width()), u32::from(d.height()));
    check_size(w, h)?;
    let mut canvas = vec![0u8; w as usize * h as usize * 4];
    let f = d
        .read_next_frame()
        .map_err(|e| format!("GIF: {e}"))?
        .ok_or_else(|| "GIF: no frame".to_string())?;
    // The first frame, at its offset on the logical screen.
    let (fl, ft, fw, fh) = (
        f.left as usize,
        f.top as usize,
        f.width as usize,
        f.height as usize,
    );
    for y in 0..fh {
        let ty = ft + y;
        if ty >= h as usize {
            break;
        }
        for x in 0..fw {
            let tx = fl + x;
            if tx >= w as usize {
                break;
            }
            let s = (y * fw + x) * 4;
            let t = (ty * w as usize + tx) * 4;
            canvas[t..t + 4].copy_from_slice(&f.buffer[s..s + 4]);
        }
    }
    Ok((
        Pixels {
            width: w,
            height: h,
            rgba: premultiply(&canvas, 4, false),
        },
        w,
        h,
        None,
    ))
}

fn decode_webp(data: &[u8]) -> Result<Decoded, String> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(data))
        .map_err(|e| format!("WebP: {e}"))?;
    let (w, h) = d.dimensions();
    check_size(w, h)?;
    let ch = if d.has_alpha() { 4 } else { 3 };
    let size = d
        .output_buffer_size()
        .ok_or_else(|| "WebP: too large".to_string())?;
    let mut buf = vec![0; size];
    d.read_image(&mut buf).map_err(|e| format!("WebP: {e}"))?;
    Ok((
        Pixels {
            width: w,
            height: h,
            rgba: premultiply(&buf, ch, false),
        },
        w,
        h,
        None,
    ))
}

/// Box-filter reduction so that neither side exceeds `max`.
fn reduce(p: Pixels, max: u32) -> Pixels {
    let k = p.width.max(p.height).div_ceil(max).max(1);
    if k == 1 {
        return p;
    }
    let (w, h) = (p.width.div_ceil(k), p.height.div_ceil(k));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for oy in 0..h {
        for ox in 0..w {
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for y in oy * k..((oy + 1) * k).min(p.height) {
                for x in ox * k..((ox + 1) * k).min(p.width) {
                    let i = (y as usize * p.width as usize + x as usize) * 4;
                    for (a, v) in acc.iter_mut().zip(&p.rgba[i..i + 4]) {
                        *a += u32::from(*v);
                    }
                    n += 1;
                }
            }
            let o = (oy as usize * w as usize + ox as usize) * 4;
            for (d, a) in out[o..o + 4].iter_mut().zip(acc) {
                *d = (a / n.max(1)) as u8;
            }
        }
    }
    Pixels {
        width: w,
        height: h,
        rgba: out,
    }
}

// ------------------------------------------------------------ SVG

/// Fonts for SVG text: the system's, and the bundled IBM Plex Sans as the
/// family used when a named one is missing.
fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.load_font_data(crate::font::REGULAR.to_vec());
        db.load_font_data(crate::font::BOLD.to_vec());
        let f = "IBM Plex Sans";
        db.set_sans_serif_family(f);
        db.set_serif_family(f);
        db.set_monospace_family(f);
        db.set_cursive_family(f);
        db.set_fantasy_family(f);
        Arc::new(db)
    }))
}

fn load_svg(bytes: &[u8], dir: Option<&FsPath>) -> Result<Picture, String> {
    let missing: Arc<Mutex<Vec<String>>> = Arc::default();
    let m2 = Arc::clone(&missing);
    let select: usvg::FontSelectionFn<'static> = Box::new(move |font, db| {
        use usvg::FontFamily as F;
        let named: Vec<String> = font
            .families()
            .iter()
            .filter_map(|f| match f {
                F::Named(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        let style = match font.style() {
            usvg::FontStyle::Normal => usvg::fontdb::Style::Normal,
            usvg::FontStyle::Italic => usvg::fontdb::Style::Italic,
            usvg::FontStyle::Oblique => usvg::fontdb::Style::Oblique,
        };
        let q = |families: &[usvg::fontdb::Family<'_>]| {
            db.query(&usvg::fontdb::Query {
                families,
                weight: usvg::fontdb::Weight(font.weight()),
                stretch: usvg::fontdb::Stretch::Normal,
                style,
            })
        };
        let exact: Vec<usvg::fontdb::Family<'_>> = font
            .families()
            .iter()
            .map(|f| match f {
                F::Serif => usvg::fontdb::Family::Serif,
                F::SansSerif => usvg::fontdb::Family::SansSerif,
                F::Cursive => usvg::fontdb::Family::Cursive,
                F::Fantasy => usvg::fontdb::Family::Fantasy,
                F::Monospace => usvg::fontdb::Family::Monospace,
                F::Named(s) => usvg::fontdb::Family::Name(s),
            })
            .collect();
        if let Some(id) = q(&exact) {
            return Some(id);
        }
        if let Ok(mut g) = m2.lock() {
            let n = if named.is_empty() {
                "(none)".to_string()
            } else {
                named.join(", ")
            };
            if !g.contains(&n) {
                g.push(n);
            }
        }
        q(&[usvg::fontdb::Family::Name("IBM Plex Sans")])
    });
    let opt = usvg::Options {
        resources_dir: dir.map(FsPath::to_path_buf),
        font_family: "IBM Plex Sans".into(),
        fontdb: fontdb(),
        font_resolver: usvg::FontResolver {
            select_font: select,
            select_fallback: usvg::FontResolver::default_fallback_selector(),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &opt).map_err(|e| format!("SVG: {e}"))?;
    let mut notes: Vec<String> = missing
        .lock()
        .map(|g| {
            g.iter()
                .map(|f| format!("SVG font not found: {f}; drawn with IBM Plex Sans"))
                .collect()
        })
        .unwrap_or_default();
    let mut reasons = Vec::new();
    survey(tree.root(), &mut reasons);
    reasons.sort();
    reasons.dedup();
    if !reasons.is_empty() {
        notes.push(format!(
            "SVG parts drawn as pictures at 300 dpi (not vectors): {}",
            reasons.join(", ")
        ));
    }
    Ok(Picture {
        kind: Kind::Svg {
            tree: Arc::new(tree),
        },
        notes,
    })
}

/// Why a group cannot be drawn as display-list vectors (`None`: it can).
fn group_unsupported(g: &usvg::Group) -> Option<&'static str> {
    if g.clip_path().is_some() {
        Some("clip paths")
    } else if g.mask().is_some() {
        Some("masks")
    } else if !g.filters().is_empty() {
        Some("filters")
    } else if g.opacity().get() < 1.0 {
        Some("group opacity")
    } else if g.blend_mode() != usvg::BlendMode::Normal {
        Some("blend modes")
    } else {
        None
    }
}

fn paint_unsupported(p: &usvg::Paint) -> Option<&'static str> {
    match p {
        usvg::Paint::Color(_) => None,
        usvg::Paint::LinearGradient(_) | usvg::Paint::RadialGradient(_) => Some("gradients"),
        usvg::Paint::Pattern(_) => Some("patterns"),
    }
}

fn path_unsupported(p: &usvg::Path) -> Option<&'static str> {
    if let Some(r) = p.fill().and_then(|f| paint_unsupported(f.paint())) {
        return Some(r);
    }
    if let Some(s) = p.stroke() {
        if let Some(r) = paint_unsupported(s.paint()) {
            return Some(r);
        }
        if s.dasharray().is_some() && s.dashoffset() != 0.0 {
            return Some("dash offsets");
        }
    }
    None
}

fn survey(g: &usvg::Group, out: &mut Vec<&'static str>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(c) => match group_unsupported(c) {
                Some(r) => out.push(r),
                None => survey(c, out),
            },
            usvg::Node::Path(p) => {
                if let Some(r) = path_unsupported(p) {
                    out.push(r);
                }
            }
            usvg::Node::Image(i) => {
                if matches!(i.kind(), usvg::ImageKind::SVG(_)) {
                    out.push("nested SVG images");
                }
            }
            usvg::Node::Text(t) => survey(t.flattened(), out),
        }
    }
}

fn affine(t: usvg::Transform) -> Affine {
    Affine::new(
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
        f64::from(t.tx),
        f64::from(t.ty),
    )
}

fn color(c: usvg::Color, opacity: f32) -> Color {
    Color::rgba(
        c.red,
        c.green,
        c.blue,
        (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn dl_path(p: &usvg::tiny_skia_path::Path) -> Path {
    use usvg::tiny_skia_path::PathSegment as S;
    let mut out = Path::new();
    let mut last = Point::ORIGIN;
    let pt = |q: usvg::tiny_skia_path::Point| Point::new(f64::from(q.x), f64::from(q.y));
    for s in p.segments() {
        match s {
            S::MoveTo(a) => {
                last = pt(a);
                out.move_to(last);
            }
            S::LineTo(a) => {
                last = pt(a);
                out.line_to(last);
            }
            S::QuadTo(c, a) => {
                let (c, a) = (pt(c), pt(a));
                let c1 = Point::new(
                    last.x + 2.0 / 3.0 * (c.x - last.x),
                    last.y + 2.0 / 3.0 * (c.y - last.y),
                );
                let c2 = Point::new(a.x + 2.0 / 3.0 * (c.x - a.x), a.y + 2.0 / 3.0 * (c.y - a.y));
                out.cubic_to(c1, c2, a);
                last = a;
            }
            S::CubicTo(c1, c2, a) => {
                last = pt(a);
                out.cubic_to(pt(c1), pt(c2), last);
            }
            S::Close => {
                out.close();
            }
        }
    }
    out
}

struct Conv {
    /// Device pixels per SVG user unit for rasterised parts.
    px_per_unit: f64,
}

impl Conv {
    fn nodes(&self, g: &usvg::Group, out: &mut Vec<Item>) {
        for n in g.children() {
            match n {
                usvg::Node::Group(c) => {
                    if group_unsupported(c).is_some() {
                        self.raster(n, out);
                    } else {
                        self.nodes(c, out);
                    }
                }
                usvg::Node::Path(p) => {
                    if !p.is_visible() {
                        continue;
                    }
                    if path_unsupported(p).is_some() {
                        self.raster(n, out);
                    } else {
                        self.path(p, out);
                    }
                }
                usvg::Node::Image(i) => {
                    if i.is_visible() {
                        self.image(n, i, out);
                    }
                }
                usvg::Node::Text(t) => self.nodes(t.flattened(), out),
            }
        }
    }

    fn path(&self, p: &usvg::Path, out: &mut Vec<Item>) {
        let path = dl_path(p.data());
        let fill = p.fill().and_then(|f| match f.paint() {
            usvg::Paint::Color(c) => Some(Fill {
                color: color(*c, f.opacity().get()),
                even_odd: f.rule() == usvg::FillRule::EvenOdd,
            }),
            _ => None,
        });
        let stroke = p.stroke().and_then(|s| match s.paint() {
            usvg::Paint::Color(c) => Some(Stroke {
                width: f64::from(s.width().get()),
                color: color(*c, s.opacity().get()),
                cap: match s.linecap() {
                    usvg::LineCap::Butt => LineCap::Butt,
                    usvg::LineCap::Round => LineCap::Round,
                    usvg::LineCap::Square => LineCap::Square,
                },
                join: match s.linejoin() {
                    usvg::LineJoin::Round => LineJoin::Round,
                    usvg::LineJoin::Bevel => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                },
                dash: s
                    .dasharray()
                    .map(|d| d.iter().map(|x| f64::from(*x)).collect()),
            }),
            _ => None,
        });
        let items = if p.paint_order() == usvg::PaintOrder::StrokeAndFill && fill.is_some() {
            vec![
                Item::Path(PathItem {
                    path: path.clone(),
                    stroke,
                    fill: None,
                }),
                Item::Path(PathItem {
                    path,
                    stroke: None,
                    fill,
                }),
            ]
        } else {
            vec![Item::Path(PathItem { path, stroke, fill })]
        };
        out.push(Item::Group(Group {
            transform: affine(p.abs_transform()),
            clip: None,
            items,
        }));
    }

    fn image(&self, n: &usvg::Node, i: &usvg::Image, out: &mut Vec<Item>) {
        let (format, data) = match i.kind() {
            usvg::ImageKind::PNG(d) => (RasterFormat::Png, d),
            usvg::ImageKind::JPEG(d) => (RasterFormat::Jpeg, d),
            usvg::ImageKind::GIF(d) => (RasterFormat::Gif, d),
            usvg::ImageKind::WEBP(d) => (RasterFormat::Webp, d),
            usvg::ImageKind::SVG(_) => {
                self.raster(n, out);
                return;
            }
        };
        let Ok(px) = decode_raster(format, data) else {
            return;
        };
        let s = i.size();
        out.push(Item::Group(Group {
            transform: affine(i.abs_transform()),
            clip: None,
            items: vec![Item::Image(ImageItem {
                rect: BBox {
                    min: Point::ORIGIN,
                    max: Point::new(f64::from(s.width()), f64::from(s.height())),
                },
                data: Arc::clone(data),
                format,
                width: px.width,
                height: px.height,
                pixels: Some(Arc::new(reduce(px, MAX_DECODED_SIDE))),
            })],
        }));
    }

    /// A node drawn by resvg into a picture over its layer box.
    fn raster(&self, n: &usvg::Node, out: &mut Vec<Item>) {
        let Some(b) = n.abs_layer_bounding_box() else {
            return;
        };
        let (bw, bh) = (f64::from(b.width()), f64::from(b.height()));
        let mut k = self.px_per_unit;
        let side = bw.max(bh) * k;
        if side > MAX_FALLBACK_SIDE {
            k *= MAX_FALLBACK_SIDE / side;
        }
        let (pw, ph) = (
            (bw * k).ceil().max(1.0) as u32,
            (bh * k).ceil().max(1.0) as u32,
        );
        let Some(mut pix) = tiny_skia::Pixmap::new(pw, ph) else {
            return;
        };
        // resvg applies the node's own (relative) transform and shifts by
        // the layer box: hand it scale * shift * parent * unshift.
        let parent = match n {
            usvg::Node::Group(g) => g
                .abs_transform()
                .pre_concat(g.transform().invert().unwrap_or_default()),
            other => other.abs_transform(),
        };
        let (bx, by) = (b.x(), b.y());
        let t = tiny_skia::Transform::from_scale(k as f32, k as f32)
            .pre_translate(-bx, -by)
            .pre_concat(parent)
            .pre_translate(bx, by);
        if resvg::render_node(n, t, &mut pix.as_mut()).is_none() {
            return;
        }
        let Ok(png) = pix.encode_png() else { return };
        out.push(Item::Image(ImageItem {
            rect: BBox {
                min: Point::new(f64::from(b.x()), f64::from(b.y())),
                max: Point::new(f64::from(b.x()) + bw, f64::from(b.y()) + bh),
            },
            data: Arc::new(png),
            format: RasterFormat::Png,
            width: pw,
            height: ph,
            pixels: Some(Arc::new(Pixels {
                width: pw,
                height: ph,
                rgba: pix.take(),
            })),
        }));
    }
}

fn draw_svg(tree: &usvg::Tree, rect: BBox) -> Vec<Item> {
    let s = tree.size();
    let (sw, sh) = (f64::from(s.width()), f64::from(s.height()));
    if sw <= 0.0 || sh <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Vec::new();
    }
    let (kx, ky) = (rect.width() / sw, rect.height() / sh);
    let conv = Conv {
        px_per_unit: kx.max(ky) * FALLBACK_PX_PER_MM,
    };
    let mut items = Vec::new();
    conv.nodes(tree.root(), &mut items);
    vec![Item::Group(Group {
        transform: Affine::scale(kx, ky).then(&Affine::translate(rect.min.x, rect.min.y)),
        clip: Some(rect),
        items,
    })]
}

// ------------------------------------------------------------ placeholder

/// A frame with a cross and the file name, for a picture that cannot be
/// read.
pub fn placeholder(rect: BBox, name: &str) -> Vec<Item> {
    let ink = Color::rgb(200, 30, 30);
    let st = Stroke::solid(0.25, ink);
    let (a, b) = (rect.min, rect.max);
    let mut x = Path::new();
    x.move_to(a)
        .line_to(b)
        .move_to(Point::new(b.x, a.y))
        .line_to(Point::new(a.x, b.y));
    let size = (rect.height() / 8.0).clamp(1.0, 3.5);
    vec![
        Item::stroked(Path::rect(&rect), st.clone()),
        Item::stroked(x, st),
        Item::Text(TextRun {
            text: name.to_string(),
            at: Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
            size,
            h_align: HAlign::Center,
            v_align: VAlign::Center,
            rotation: 0.0,
            bold: false,
            italic: false,
            color: ink,
            invisible: false,
        }),
    ]
}

// ------------------------------------------------------------ store

/// Size and modification time of a file: a change means read it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

pub fn stamp(p: &FsPath) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok()?;
    Some(Stamp {
        len: m.len(),
        modified: m.modified().ok(),
    })
}

type Entry = (Option<Stamp>, Result<Arc<Picture>, String>);
type InfoEntry = (Option<Stamp>, Result<Info, String>);

/// Pictures of a document by path, read on first use and again when the
/// file's size or time changes. Relative paths are resolved against the
/// document's folder.
#[derive(Default)]
pub struct Pictures {
    dir: RwLock<Option<PathBuf>>,
    cache: Mutex<HashMap<PathBuf, Entry>>,
    infos: Mutex<HashMap<PathBuf, InfoEntry>>,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Pictures({:?})",
            self.dir.read().ok().and_then(|d| d.clone())
        )
    }
}

impl Pictures {
    pub fn new(dir: Option<PathBuf>) -> Pictures {
        Pictures {
            dir: RwLock::new(dir),
            cache: Mutex::default(),
            infos: Mutex::default(),
        }
    }

    /// The folder relative paths start from.
    pub fn set_dir(&self, dir: Option<PathBuf>) {
        if let Ok(mut d) = self.dir.write() {
            *d = dir;
        }
    }

    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.read().ok().and_then(|d| d.clone())
    }

    /// The file a stored path names.
    pub fn resolve(&self, path: &str) -> PathBuf {
        let p = PathBuf::from(path.replace('\\', "/"));
        if p.is_absolute() {
            return p;
        }
        match self.dir() {
            Some(d) => d.join(p),
            None => p,
        }
    }

    /// The file's current stamp (`None`: missing).
    pub fn stamp(&self, path: &str) -> Option<Stamp> {
        stamp(&self.resolve(path))
    }

    /// Size and description from the file's header (quick: for commands
    /// and the editor's thread), read again when the file changed.
    pub fn info(&self, path: &str) -> Result<Info, String> {
        if path.trim().is_empty() {
            return Err("no file given".into());
        }
        let file = self.resolve(path);
        let now = stamp(&file);
        if let Ok(g) = self.infos.lock() {
            if let Some((st, r)) = g.get(&file) {
                if *st == now {
                    return r.clone();
                }
            }
        }
        let r = match now {
            None => Err(format!("file not found: {}", file.display())),
            Some(st) if st.len > MAX_FILE_BYTES => Err(format!(
                "{}: larger than {} MB",
                file.display(),
                MAX_FILE_BYTES >> 20
            )),
            Some(_) => std::fs::read(&file)
                .map_err(|e| format!("{}: {e}", file.display()))
                .and_then(|b| {
                    probe(&b, file.parent()).map_err(|e| format!("{}: {e}", file.display()))
                }),
        };
        if let Ok(mut g) = self.infos.lock() {
            if g.len() > 1024 {
                g.clear();
            }
            g.insert(file, (now, r.clone()));
        }
        r
    }

    /// The picture, read again when the file changed.
    pub fn get(&self, path: &str) -> Result<Arc<Picture>, String> {
        if path.trim().is_empty() {
            return Err("no file given".into());
        }
        let file = self.resolve(path);
        let now = stamp(&file);
        if let Ok(g) = self.cache.lock() {
            if let Some((st, r)) = g.get(&file) {
                if *st == now {
                    return r.clone();
                }
            }
        }
        let r = read(&file, now).map(Arc::new);
        if let Ok(mut g) = self.cache.lock() {
            if g.len() > 256 {
                g.clear();
            }
            g.insert(file, (now, r.clone()));
        }
        r
    }
}

fn read(file: &FsPath, st: Option<Stamp>) -> Result<Picture, String> {
    let Some(st) = st else {
        return Err(format!("file not found: {}", file.display()));
    };
    if st.len > MAX_FILE_BYTES {
        return Err(format!(
            "{}: larger than {} MB",
            file.display(),
            MAX_FILE_BYTES >> 20
        ));
    }
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    load(bytes, file.parent()).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_formats() {
        assert_eq!(
            RasterFormat::sniff(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
            Some(RasterFormat::Png)
        );
        assert_eq!(
            RasterFormat::sniff(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(RasterFormat::Jpeg)
        );
        assert_eq!(RasterFormat::sniff(b"GIF89a.."), Some(RasterFormat::Gif));
        assert_eq!(
            RasterFormat::sniff(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(RasterFormat::Webp)
        );
        assert!(load(b"hello".to_vec(), None).is_err());
    }

    #[test]
    fn reduce_averages_blocks() {
        let p = Pixels {
            width: 4,
            height: 2,
            rgba: [[0u8, 0, 0, 255], [255, 255, 255, 255]]
                .iter()
                .cycle()
                .take(8)
                .flatten()
                .copied()
                .collect(),
        };
        let r = reduce(p, 2);
        assert_eq!((r.width, r.height), (2, 1));
        assert!((126..=128).contains(&r.rgba[0]), "{:?}", r.rgba);
    }

    #[test]
    fn missing_file_is_an_error_not_a_panic() {
        let s = Pictures::new(Some(PathBuf::from("/nonexistent-kdraft")));
        let e = s.get("a/b.png").unwrap_err();
        assert!(e.contains("file not found"), "{e}");
        assert!(s.stamp("a/b.png").is_none());
        let items = placeholder(
            BBox {
                min: Point::ORIGIN,
                max: Point::new(20.0, 10.0),
            },
            "b.png",
        );
        assert_eq!(items.len(), 3);
    }
}

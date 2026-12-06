//! Placed pictures: `item.add_image` and `item.set_image`, the stored
//! path of a picture file, and pasted bitmaps written next to the
//! document.

use std::path::{Path, PathBuf};

use kdraft_board::geom::{BBox, Point};
use kdraft_doc::{GraphicShape, Item};
use serde::Deserialize;

use crate::commands::{graphic, ids_arg, item_mut, p, page_arg, positive, spec, P2};
use crate::error::{EngineError, R};
use crate::registry::{opt, ArgType as T, CommandKind, Outcome, Registry};
use crate::session::Session;

/// Ratios closer than this count as the same aspect.
const ASPECT_TOL: f64 = 0.005;
/// Space between pictures placed together, mm.
const GAP: f64 = 5.0;

pub(crate) fn register(r: &mut Registry) {
    r.add(
        spec(
            "item.add_image",
            "Add image",
            CommandKind::Edit,
            "Adds a picture file (PNG, JPEG, GIF, WebP, SVG) and selects it; several files (paths) go side by side, centred together. The file is linked, not embedded: its path is stored relative to the document's folder. Default size: the picture's own (pixels at the file's density, else 96 per inch; SVG user units at 96 per inch), reduced to fit the drawing area.",
            vec![
                opt("path", T::String, "picture file (absolute, or relative to the document's folder)"),
                opt("paths", T::StringList, "several picture files instead of path"),
                opt("at", T::Point, "sheet position of the picture's centre (default: middle of the drawing area)"),
                opt("width", T::Number, "width, mm (alone: height follows the aspect ratio)"),
                opt("height", T::Number, "height, mm (alone: width follows the aspect ratio)"),
                opt("page", T::Id, "page id (default: current)"),
            ],
        ),
        add_image,
    );
    r.add(
        spec(
            "item.set_image",
            "Image options",
            CommandKind::Edit,
            "Changes pictures: replaces the file, sets width and/or height (with the aspect ratio kept when it is locked and only one is given), locks or frees the aspect ratio, returns to the original size, or moves the centre.",
            vec![
                opt("ids", T::IdList, "pictures (default: the selection)"),
                opt("path", T::String, "new picture file (the width stays; the height follows the new picture's aspect ratio when locked)"),
                opt("width", T::Number, "width, mm"),
                opt("height", T::Number, "height, mm"),
                opt("keep_aspect", T::Bool, "lock the aspect ratio"),
                opt("original", T::Bool, "the picture's own size (keeps the top-left corner)"),
                opt("at", T::Point, "sheet position of the centre"),
            ],
        ),
        set_image,
    );
}

/// The path stored for picture file `file`: relative to the document's
/// folder when it has one and both resolve, else absolute; `/`-separated.
pub fn stored_path(file: &Path, doc_path: Option<&Path>) -> String {
    match doc_path {
        Some(d) => crate::relative_board_path(file, d),
        None => std::fs::canonicalize(file)
            .map(|c| strip_verbatim(&c))
            .unwrap_or_else(|_| file.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/"),
    }
}

fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

/// `w` x `h` reduced (aspect kept) to fit `area`.
pub fn fit_size(w: f64, h: f64, area: Option<BBox>) -> (f64, f64) {
    let Some(a) = area else { return (w, h) };
    let k = (a.width() / w).min(a.height() / h).min(1.0);
    if k.is_finite() && k > 0.0 {
        (w * k, h * k)
    } else {
        (w, h)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArgs {
    path: Option<String>,
    paths: Option<Vec<String>>,
    at: Option<P2>,
    width: Option<f64>,
    height: Option<f64>,
    page: Option<String>,
}

fn add_image(s: &mut Session, a: AddArgs) -> R<Outcome> {
    let pi = page_arg(s, a.page.as_deref())?;
    let mut list: Vec<String> = a.path.into_iter().collect();
    list.extend(a.paths.unwrap_or_default());
    if list.is_empty() {
        return Err(EngineError::invalid("give a picture file (path or paths)"));
    }
    let width = a.width.map(|w| positive(w, "width")).transpose()?;
    let height = a.height.map(|h| positive(h, "height")).transpose()?;
    let area = s.drawing_area(pi);
    // Each picture's file and size.
    let mut parts = Vec::new();
    for q in &list {
        let file = s.pictures.resolve(q);
        let (nw, nh) = s
            .pictures
            .info(&file.to_string_lossy())
            .map_err(|e| EngineError::invalid(format!("cannot read the picture: {e}")))?
            .natural_mm;
        let (w, h, keep) = match (width, height) {
            (Some(w), Some(h)) => (w, h, ((w / h) / (nw / nh) - 1.0).abs() < ASPECT_TOL),
            (Some(w), None) => (w, w * nh / nw, true),
            (None, Some(h)) => (h * nw / nh, h, true),
            (None, None) => {
                let (w, h) = fit_size(nw, nh, area);
                (w, h, true)
            }
        };
        parts.push((file, w, h, keep));
    }
    // Side by side, centred together; reduced as a row when wider than
    // the drawing area.
    // The gaps keep their size: only the pictures shrink.
    let gaps = GAP * (parts.len() - 1) as f64;
    let gap = if parts.len() > 1 { GAP } else { 0.0 };
    let mut total: f64 = parts.iter().map(|x| x.1).sum::<f64>() + gaps;
    if width.is_none() && height.is_none() && parts.len() > 1 {
        if let Some(r) = area {
            let k = ((r.width() - gaps) / (total - gaps)).clamp(0.01, 1.0);
            for x in &mut parts {
                x.1 *= k;
                x.2 *= k;
            }
            total = (total - gaps) * k + gaps;
        }
    }
    let c = match a.at {
        Some(v) => p(v)?,
        None => area.map_or(Point::new(100.0, 100.0), |r| {
            Point::new((r.min.x + r.max.x) / 2.0, (r.min.y + r.max.y) / 2.0)
        }),
    };
    let mut x = c.x - total / 2.0;
    let mut ids = Vec::new();
    for (file, w, h, keep) in parts {
        let path = stored_path(&file, s.doc_path());
        let item = graphic(GraphicShape::Image {
            at: Point::new(x, c.y - h / 2.0),
            path,
            width: w,
            height: h,
            keep_aspect: keep,
        });
        x += w + gap;
        if let Some(id) = item.id().cloned() {
            ids.push(id);
        }
        s.doc_mut().pages[pi].items.push(item);
    }
    crate::commands::select_items(s, pi, ids.clone());
    Ok(Outcome::created(ids))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetArgs {
    ids: Option<Vec<String>>,
    path: Option<String>,
    width: Option<f64>,
    height: Option<f64>,
    keep_aspect: Option<bool>,
    original: Option<bool>,
    at: Option<P2>,
}

fn set_image(s: &mut Session, a: SetArgs) -> R<Outcome> {
    let width = a.width.map(|w| positive(w, "width")).transpose()?;
    let height = a.height.map(|h| positive(h, "height")).transpose()?;
    let centre = a.at.map(p).transpose()?;
    let new_file = a.path.as_ref().map(|q| s.pictures.resolve(q));
    let new_pic = match &new_file {
        Some(f) => Some(
            s.pictures
                .info(&f.to_string_lossy())
                .map_err(|e| EngineError::invalid(format!("cannot read the picture: {e}")))?
                .natural_mm,
        ),
        None => None,
    };
    let new_path = new_file.as_ref().map(|f| stored_path(f, s.doc_path()));
    let (pi, ids) = ids_arg(s, a.ids.clone())?;
    // Natural sizes of the current files, read before borrowing the page.
    let mut natural = Vec::new();
    for id in &ids {
        let n = match s.doc().pages[pi].item(id) {
            Some(Item::Graphic(g)) => match &g.shape {
                GraphicShape::Image { path, .. }
                    if a.original == Some(true) && new_pic.is_none() =>
                {
                    Some(
                        s.pictures
                            .info(path)
                            .map_err(|e| {
                                EngineError::invalid(format!("cannot read the picture: {e}"))
                            })?
                            .natural_mm,
                    )
                }
                _ => None,
            },
            _ => None,
        };
        natural.push(n);
    }
    let mut changed = Vec::new();
    for (id, nat) in ids.iter().zip(natural) {
        let Ok(Item::Graphic(g)) = item_mut(s, pi, id) else {
            continue;
        };
        let GraphicShape::Image {
            at,
            path,
            width: w,
            height: h,
            keep_aspect,
        } = &mut g.shape
        else {
            continue;
        };
        if let Some(k) = a.keep_aspect {
            *keep_aspect = k;
        }
        if let (Some(np), Some((nw, nh))) = (&new_path, new_pic) {
            path.clone_from(np);
            if *keep_aspect {
                *h = *w * nh / nw;
            }
        }
        if a.original == Some(true) {
            let (nw, nh) = match (new_pic, nat) {
                (Some(n), _) => n,
                (None, Some(n)) => n,
                (None, None) => continue,
            };
            *w = nw;
            *h = nh;
        }
        let ratio = *w / *h;
        match (width, height) {
            (Some(nw), Some(nh)) => {
                *w = nw;
                *h = nh;
            }
            (Some(nw), None) => {
                *w = nw;
                if *keep_aspect {
                    *h = nw / ratio;
                }
            }
            (None, Some(nh)) => {
                *h = nh;
                if *keep_aspect {
                    *w = nh * ratio;
                }
            }
            (None, None) => {}
        }
        if let Some(c) = centre {
            *at = Point::new(c.x - *w / 2.0, c.y - *h / 2.0);
        }
        changed.push(id.clone());
    }
    if changed.is_empty() {
        return Err(EngineError::invalid("no picture among the items"));
    }
    Ok(Outcome::changed(&changed))
}

/// Writes a pasted bitmap (premultiplied RGBA) as a PNG in the folder
/// `<document name>_images` next to the document; the name comes from a
/// hash of the pixels, so the same picture pasted twice is one file.
/// Returns the file. Errors for a document that has never been saved.
pub fn store_pasted(doc_path: Option<&Path>, width: u32, height: u32, rgba: Vec<u8>) -> R<PathBuf> {
    let doc = doc_path.ok_or_else(|| {
        EngineError::invalid(
            "save the document first: pasted pictures are stored as files next to it",
        )
    })?;
    let mut h = blake3::Hasher::new();
    h.update(&width.to_le_bytes());
    h.update(&height.to_le_bytes());
    h.update(&rgba);
    let hex = h.finalize().to_hex();
    let stem = doc
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    let dir = doc
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        .join(format!("{stem}_images"));
    let file = dir.join(format!("pasted-{}.png", &hex[..16]));
    if file.exists() {
        return Ok(file);
    }
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::io("creating", &dir, e))?;
    let png = kdraft_render::raster::encode_png_rgba(rgba, width, height)
        .map_err(|e| EngineError::invalid(e.to_string()))?;
    std::fs::write(&file, png).map_err(|e| EngineError::io("writing", &file, e))?;
    Ok(file)
}

/// Image paths of a document re-written for a document moving from
/// `old_dir` to `new_doc` (Save as to another folder).
pub(crate) fn relink(doc: &mut kdraft_doc::Document, old_dir: &Path, new_doc: &Path) -> bool {
    let mut any = false;
    for page in &mut doc.pages {
        for it in &mut page.items {
            if let Item::Graphic(g) = it {
                if let GraphicShape::Image { path, .. } = &mut g.shape {
                    let q = PathBuf::from(path.replace('\\', "/"));
                    let abs = if q.is_absolute() { q } else { old_dir.join(q) };
                    let r = crate::relative_board_path(&abs, new_doc);
                    if &r != path {
                        *path = r;
                        any = true;
                    }
                }
            }
        }
    }
    any
}

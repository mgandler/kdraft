//! STEP models: model sources, model views and the drawing set of a model
//! without a board (front, top and right as a projection group, an
//! isometric view, overall dimensions).

use std::path::Path;
use std::sync::Arc;

use kdraft_board::geom::{BBox, Point};
use kdraft_doc::link::{Follow, Link};
use kdraft_doc::modelview::{ModelSource, ModelView, ORIENTATIONS, STYLES};
use kdraft_doc::{Anchor, Dimension, DimensionKind, Id, Item, View, ViewKind, ViewSide};
use serde::Deserialize;

use crate::commands::{add_item, ids_arg, page_arg, spec};
use crate::error::{EngineError, R};
use crate::registry::{opt, req, ArgType as T, CommandKind, Outcome, Registry};
use crate::session::Session;

pub(crate) fn register(r: &mut Registry) {
    r.add(
        spec(
            "model.add",
            "Add STEP model",
            CommandKind::Edit,
            "Adds a STEP file (.step, .stp) to the document's model sources and reads it (a first read compiles the kernel and imports the file, which can take a minute).",
            vec![req("path", T::String, "STEP file")],
        ),
        model_add,
    );
    r.add(
        spec(
            "item.add_model_view",
            "Model view",
            CommandKind::Edit,
            "Adds a view of a STEP model: orientation (front, back, left, right, top, bottom, isometric, dimetric, isometric_below, dimetric_below, free), style (visible, hidden, shaded, shaded_edges). `_below` looks at the model from underneath, which is not the same as mirroring a view from above (item.set_side).",
            vec![
                opt("page", T::String, "page id (default: current page)"),
                opt("model", T::String, "model source id (default: the first)"),
                opt("orientation", T::String, "front, back, left, right, top, bottom, isometric, dimetric, isometric_below, dimetric_below or free"),
                opt("style", T::String, "visible, hidden, shaded or shaded_edges"),
                opt("scale", T::Number, "sheet mm per model mm (default: fits the drawing area)"),
                opt("at", T::Point, "sheet position of the view's centre"),
            ],
        ),
        add_model_view,
    );
    r.add(
        spec(
            "view.set_model",
            "Model view options",
            CommandKind::Edit,
            "Changes model views: orientation (including isometric_below and dimetric_below, the same cameras from underneath), free azimuth and elevation (degrees), style, hidden-line method (auto, mesh, exact), the assembly nodes shown (paths; empty list: all), line widths. To mirror or turn a view rather than move the camera, use item.set_side and item.set_rotation.",
            vec![
                opt("ids", T::IdList, "views (default: the selection)"),
                opt("orientation", T::String, "orientation"),
                opt("azimuth", T::Number, "free orientation: degrees"),
                opt("elevation", T::Number, "free orientation: degrees"),
                opt("style", T::String, "visible, hidden, shaded or shaded_edges"),
                opt("method", T::String, "auto, mesh or exact"),
                opt("nodes", T::StringList, "node paths shown (empty: all)"),
                opt("widths", T::Point, "visible and hidden line widths, mm"),
            ],
        ),
        set_model,
    );
    r.add(
        spec(
            "view.add_section",
            "Section view",
            CommandKind::Edit,
            "Adds a section view of a model view: the cutting line runs from `from` to `to` in the parent's drawing plane (mm at 1:1, x right, y up); the section is seen to the left of from -> to, or to the right with flip. It is placed in projection to the parent (first or third angle as the document says) unless `at` is given.",
            vec![
                opt("view", T::Id, "the parent model view (default: the selected one)"),
                req("from", T::Point, "start of the cutting line"),
                req("to", T::Point, "end of the cutting line"),
                opt("letter", T::String, "letter (default: the next free one)"),
                opt("flip", T::Bool, "seen from the other side"),
                opt("at", T::Point, "sheet position of the section view"),
            ],
        ),
        add_section,
    );
    r.add(
        spec(
            "view.set_section",
            "Section options",
            CommandKind::Edit,
            "Changes section views: the cutting line, its offset along the viewing direction (mm), flip, letter, the parts not cut (node paths; empty list: all are cut), the hatch spacing (mm on paper), the colour of the cutting-line mark (null: the document's).",
            vec![
                opt("ids", T::IdList, "section views (default: the selection)"),
                opt("from", T::Point, "start of the cutting line"),
                opt("to", T::Point, "end of the cutting line"),
                opt("offset", T::Number, "plane offset, mm"),
                opt("flip", T::Bool, "seen from the other side"),
                opt("letter", T::String, "letter"),
                opt("exclude", T::StringList, "node paths drawn whole"),
                opt("hatch", T::Number, "hatch spacing, mm"),
                opt(
                    "color",
                    T::String,
                    "colour of the cutting-line mark, #RRGGBB (null: the document's)",
                ),
            ],
        ),
        set_section,
    );
    r.add(
        spec(
            "document.set_section_color",
            "Set cutting line colour",
            CommandKind::Edit,
            "Sets the colour of every cutting-line mark that has no colour of its own (line, ends, arrows and letters). Null or omitted: black, as ISO 128-44 draws them.",
            vec![opt(
                "color",
                T::String,
                "colour, #RRGGBB (null or omitted: black)",
            )],
        ),
        document_set_section_color,
    );
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionColorArgs {
    #[serde(default, deserialize_with = "crate::commands_style::some")]
    color: Option<serde_json::Value>,
}

fn document_set_section_color(s: &mut Session, a: SectionColorArgs) -> R<Outcome> {
    let c = crate::commands_style::color_opt(a.color.as_ref())?
        .flatten()
        .unwrap_or(kdraft_doc::style::Rgba::BLACK);
    s.doc_mut().styles.section_color = c;
    Ok(Outcome::default())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddSectionArgs {
    view: Option<String>,
    from: [f64; 2],
    to: [f64; 2],
    letter: Option<String>,
    flip: Option<bool>,
    at: Option<[f64; 2]>,
}

fn finite2(p: [f64; 2], what: &str) -> R<[f64; 2]> {
    if p[0].is_finite() && p[1].is_finite() {
        Ok(p)
    } else {
        Err(EngineError::invalid(format!("{what} must be finite")))
    }
}

fn check_letter(l: &str) -> R<String> {
    let l = l.trim();
    if l.is_empty() || l.len() > 3 || !l.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(EngineError::invalid(
            "a section letter is one to three letters or digits",
        ));
    }
    Ok(l.to_uppercase())
}

/// The selected (or named) model view that is not a section itself.
fn parent_view(s: &Session, id: Option<String>) -> R<(usize, View)> {
    let id = match id {
        Some(i) => Id(i),
        None => s
            .selection
            .items
            .iter()
            .find(|i| matches!(s.find_item(i).map(|x| x.1), Some(Item::View(v)) if v.kind == ViewKind::Model))
            .cloned()
            .ok_or_else(|| EngineError::invalid("select a model view first"))?,
    };
    match s.find_item(&id) {
        Some((pi, Item::View(v))) if v.kind == ViewKind::Model => Ok((pi, v.clone())),
        _ => Err(EngineError::invalid(format!("{id} is not a model view"))),
    }
}

fn add_section(s: &mut Session, a: AddSectionArgs) -> R<Outcome> {
    let (pi, parent) = parent_view(s, a.view)?;
    let (from, to) = (finite2(a.from, "from")?, finite2(a.to, "to")?);
    if ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt() < 1e-6 {
        return Err(EngineError::invalid(
            "the cutting line needs two different points",
        ));
    }
    let letter = match a.letter {
        Some(l) => check_letter(&l)?,
        None => kdraft_doc::modelview::next_letter(s.doc()),
    };
    let pmv = parent
        .model_view()
        .ok_or_else(|| EngineError::invalid("the parent has no model"))?;
    let sec = kdraft_doc::modelview::Section {
        parent: parent.id.0.clone(),
        from,
        to,
        letter,
        flip: a.flip.unwrap_or(false),
        ..Default::default()
    };
    let mv = ModelView {
        model: pmv.model.clone(),
        orientation: "section".into(),
        nodes: pmv.nodes.clone(),
        ..Default::default()
    };
    let mut v = View {
        id: Id::new_v4(),
        kind: ViewKind::Model,
        side: ViewSide::Front,
        scale: parent.scale,
        rotation: parent.rotation,
        at: parent.at,
        layers: Vec::new(),
        crop: None,
        parent: Some(parent.id.clone()),
        style: None,
        frame: false,
        drill_marks: None,
        render: None,
        assembly: Default::default(),
        label: Default::default(),
        extra: Vec::new(),
    };
    v.set_model_view(&mv);
    v.set_section(&sec);
    // Resolve it now to fit the crop and find the place.
    let mut probe = (*s.doc_arc()).clone();
    probe.pages[pi].items.push(Item::View(v.clone()));
    s.models.refresh_sections(&probe);
    v.crop = s.models.fit_crop(&v);
    let at = match a.at {
        Some(p) => {
            let p = finite2(p, "at")?;
            Point::new(p[0], p[1])
        }
        None => {
            let area = s.drawing_area(pi);
            section_place(s, pi, area, &parent, &v, &sec)
        }
    };
    v.at = at;
    let off = Point::new(at.x - parent.at.x, at.y - parent.at.y);
    v.extra.push(
        Link {
            to: parent.id.clone(),
            follow: vec![Follow::Position, Follow::Scale],
            offset: off,
            extra: Vec::new(),
        }
        .to_value(),
    );
    add_item(s, pi, Item::View(v))
}

/// Where a section view goes: along the viewing direction from the
/// parent (first angle) or against it (third angle), clear of both.
fn section_place(
    s: &Session,
    pi: usize,
    area: Option<BBox>,
    parent: &View,
    v: &View,
    sec: &kdraft_doc::modelview::Section,
) -> Point {
    let n2 = sec.normal2();
    // Drawing y up, sheet y down; the parent's rotation turns it.
    let r = parent.rotation.to_radians();
    let (sn, cs) = r.sin_cos();
    let d = Point::new(n2[0] * cs + n2[1] * sn, n2[0] * sn - n2[1] * cs);
    let d = if third_angle(s.doc()) {
        Point::new(-d.x, -d.y)
    } else {
        d
    };
    let half = |c: Option<BBox>, scale: f64| {
        c.map_or(20.0, |c| {
            (d.x.abs() * c.width() + d.y.abs() * c.height()) / 2.0 * scale
        })
    };
    let dist = half(parent.crop, parent.scale) + half(v.crop, v.scale) + GAP;
    let first = Point::new(parent.at.x + d.x * dist, parent.at.y + d.y * dist);
    // Further out along the same direction while it would cover another
    // item (an orthographic view usually sits there already).
    let (w, h) = v.crop.map_or((40.0, 40.0), |c| {
        let (w, h) = (c.width() * v.scale, c.height() * v.scale);
        if (v.rotation / 90.0).round().rem_euclid(2.0) == 1.0 {
            (h, w)
        } else {
            (w, h)
        }
    });
    let others: Vec<BBox> = s.doc().pages[pi]
        .items
        .iter()
        .filter(|i| i.id() != Some(&parent.id))
        .filter_map(|i| s.item_bounds(i))
        .collect();
    // The parent itself: along the projection the distance keeps clear of
    // it, anywhere else on the sheet it is in the way like any other item.
    let parent_box = s.doc().pages[pi]
        .items
        .iter()
        .find(|i| i.id() == Some(&parent.id))
        .and_then(|i| s.item_bounds(i));
    let free = |c: Point, clear_of_parent: bool| {
        // Its label goes below it; a view above has its label below too.
        let b = BBox {
            min: Point::new(c.x - w / 2.0 - 2.0, c.y - h / 2.0 - 12.0),
            max: Point::new(c.x + w / 2.0 + 2.0, c.y + h / 2.0 + 12.0),
        };
        let on_sheet = area.is_none_or(|a| {
            b.min.x >= a.min.x && b.max.x <= a.max.x && b.min.y >= a.min.y && b.max.y <= a.max.y
        });
        let hits = |o: &BBox| {
            o.min.x < b.max.x && o.max.x > b.min.x && o.min.y < b.max.y && o.max.y > b.min.y
        };
        on_sheet
            && !others.iter().any(hits)
            && !(clear_of_parent && parent_box.as_ref().is_some_and(hits))
    };
    let step = (d.x.abs() * w + d.y.abs() * h).max(5.0) / 4.0;
    let along = (0..40)
        .map(|k| {
            let t = dist + step * f64::from(k);
            Point::new(parent.at.x + d.x * t, parent.at.y + d.y * t)
        })
        .find(|c| free(*c, false));
    if let Some(p) = along {
        return p;
    }
    // No room in projection: the nearest free place on the sheet (a
    // section may stand anywhere; its letters tie it to the cutting line).
    let Some(a) = area else { return first };
    let g = 5.0;
    let (nx, ny) = ((a.width() / g) as i32, (a.height() / g) as i32);
    (0..=nx)
        .flat_map(|i| {
            (0..=ny)
                .map(move |j| Point::new(a.min.x + g * f64::from(i), a.min.y + g * f64::from(j)))
        })
        .filter(|c| free(*c, true))
        .min_by(|p, q| p.dist(first).total_cmp(&q.dist(first)))
        .unwrap_or(first)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSectionArgs {
    ids: Option<Vec<String>>,
    from: Option<[f64; 2]>,
    to: Option<[f64; 2]>,
    offset: Option<f64>,
    flip: Option<bool>,
    letter: Option<String>,
    exclude: Option<Vec<String>>,
    hatch: Option<f64>,
    /// `Some(None)`: explicit null, back to the document's colour.
    #[serde(default, deserialize_with = "crate::commands_style::some")]
    color: Option<serde_json::Value>,
}

fn set_section(s: &mut Session, a: SetSectionArgs) -> R<Outcome> {
    let letter = a.letter.as_deref().map(check_letter).transpose()?;
    if let Some(h) = a.hatch {
        if !(h > 0.05 && h < 50.0) {
            return Err(EngineError::invalid(
                "hatch spacing must be between 0.05 and 50 mm",
            ));
        }
    }
    if a.offset.is_some_and(|o| !o.is_finite()) {
        return Err(EngineError::invalid("offset must be finite"));
    }
    let from = a.from.map(|p| finite2(p, "from")).transpose()?;
    let to = a.to.map(|p| finite2(p, "to")).transpose()?;
    let color = crate::commands_style::color_opt(a.color.as_ref())?;
    let (pi, ids) = ids_arg(s, a.ids.clone())?;
    let mut changed = Vec::new();
    for id in &ids {
        let Ok(Item::View(v)) = crate::commands::item_mut(s, pi, id) else {
            continue;
        };
        let Some(mut sec) = v.section() else {
            continue;
        };
        if let Some(p) = from {
            sec.from = p;
        }
        if let Some(p) = to {
            sec.to = p;
        }
        if ((sec.to[0] - sec.from[0]).powi(2) + (sec.to[1] - sec.from[1]).powi(2)).sqrt() < 1e-6 {
            return Err(EngineError::invalid(
                "the cutting line needs two different points",
            ));
        }
        if let Some(o) = a.offset {
            sec.offset = o;
        }
        if let Some(f) = a.flip {
            sec.flip = f;
        }
        if let Some(l) = &letter {
            sec.letter.clone_from(l);
        }
        if let Some(e) = &a.exclude {
            sec.exclude.clone_from(e);
        }
        if let Some(h) = a.hatch {
            sec.hatch = h;
        }
        if let Some(c) = color {
            sec.color = c;
        }
        v.set_section(&sec);
        changed.push(id.clone());
    }
    if changed.is_empty() {
        return Err(EngineError::invalid("no section view among the items"));
    }
    Ok(Outcome::changed(&changed))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArgs {
    path: String,
}

/// The id for the next model source (`m1`, `m2`, ...).
fn next_id(s: &Session) -> String {
    let have = s.doc().models();
    (1..)
        .map(|i| format!("m{i}"))
        .find(|id| !have.iter().any(|m| &m.id == id))
        .unwrap_or_else(|| "m".into())
}

/// Adds a model source for `path` (or finds the one there) and reads it.
pub(crate) fn ensure_model(s: &mut Session, path: &Path) -> R<String> {
    let rel = match s.doc_path() {
        Some(d) => crate::relative_board_path(path, d),
        None => path.display().to_string().replace('\\', "/"),
    };
    if let Some(m) = s.doc().models().into_iter().find(|m| m.file == rel) {
        return Ok(m.id);
    }
    let hash = kdraft_step::file_hash(path).map_err(|e| EngineError::invalid(e.to_string()))?;
    let id = next_id(s);
    s.doc_mut().set_model(&ModelSource {
        id: id.clone(),
        file: rel,
        hash: Some(hash),
    });
    s.load_models();
    if let Some(e) = s.models.errors.get(&id) {
        let e = e.clone();
        s.doc_mut().remove_model(&id);
        s.load_models();
        return Err(EngineError::invalid(e));
    }
    Ok(id)
}

fn model_add(s: &mut Session, a: AddArgs) -> R<Outcome> {
    let id = ensure_model(s, Path::new(&a.path))?;
    let l = s.models.get(&id).cloned();
    let mut o = Outcome::default();
    if let Some(l) = l {
        o = o.msg(format!(
            "model {id}: {} parts, {} triangles",
            l.model.parts.len(),
            l.model.triangle_count()
        ));
    }
    Ok(o)
}

fn check_orientation(o: &str) -> R<()> {
    if ORIENTATIONS.contains(&o) {
        Ok(())
    } else {
        Err(EngineError::invalid(format!(
            "orientation must be one of {ORIENTATIONS:?}, not {o}"
        )))
    }
}

fn check_style(st: &str) -> R<()> {
    if STYLES.contains(&st) {
        Ok(())
    } else {
        Err(EngineError::invalid(format!(
            "style must be one of {STYLES:?}, not {st}"
        )))
    }
}

/// A model view with its crop fitted to the model.
pub(crate) fn model_view(s: &Session, mv: &ModelView, at: Point, scale: f64) -> View {
    let mut v = View {
        id: Id::new_v4(),
        kind: ViewKind::Model,
        side: ViewSide::Front,
        scale,
        rotation: 0.0,
        at,
        layers: Vec::new(),
        crop: None,
        parent: None,
        style: None,
        frame: false,
        drill_marks: None,
        render: None,
        assembly: Default::default(),
        label: Default::default(),
        extra: Vec::new(),
    };
    v.set_model_view(mv);
    v.crop = s.models.fit_crop(&v);
    v
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddViewArgs {
    page: Option<String>,
    model: Option<String>,
    orientation: Option<String>,
    style: Option<String>,
    scale: Option<f64>,
    at: Option<[f64; 2]>,
}

fn add_model_view(s: &mut Session, a: AddViewArgs) -> R<Outcome> {
    let pi = page_arg(s, a.page.as_deref())?;
    let model = match a.model {
        Some(m) => m,
        None => s
            .doc()
            .models()
            .first()
            .map(|m| m.id.clone())
            .ok_or_else(|| EngineError::invalid("the document has no STEP model (model.add)"))?,
    };
    if s.doc().model(&model).is_none() {
        return Err(EngineError::invalid(format!("no model {model}")));
    }
    let mut mv = ModelView {
        model,
        ..Default::default()
    };
    if let Some(o) = a.orientation {
        check_orientation(&o)?;
        mv.orientation = o;
    }
    if let Some(st) = a.style {
        check_style(&st)?;
        mv.style = st;
    }
    let area = s.drawing_area(pi);
    let at = match a.at {
        Some([x, y]) if x.is_finite() && y.is_finite() => Point::new(x, y),
        Some(_) => return Err(EngineError::invalid("at must be finite")),
        None => area.map_or(Point::new(100.0, 100.0), |r| r.center()),
    };
    let mut v = model_view(s, &mv, at, 1.0);
    v.scale = match a.scale {
        Some(x) if x > 0.0 && x.is_finite() => x,
        Some(_) => return Err(EngineError::invalid("scale must be positive")),
        None => match (v.crop, area) {
            (Some(c), Some(r)) => {
                kdraft_doc::choose_scale(c.width(), c.height(), r.width() * 0.6, r.height() * 0.6)
                    .unwrap_or(1.0)
            }
            _ => 1.0,
        },
    };
    add_item(s, pi, Item::View(v))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetArgs {
    ids: Option<Vec<String>>,
    orientation: Option<String>,
    azimuth: Option<f64>,
    elevation: Option<f64>,
    style: Option<String>,
    method: Option<String>,
    nodes: Option<Vec<String>>,
    widths: Option<[f64; 2]>,
}

fn set_model(s: &mut Session, a: SetArgs) -> R<Outcome> {
    if let Some(o) = &a.orientation {
        check_orientation(o)?;
    }
    if let Some(st) = &a.style {
        check_style(st)?;
    }
    if let Some(m) = &a.method {
        if !["auto", "mesh", "exact"].contains(&m.as_str()) {
            return Err(EngineError::invalid("method must be auto, mesh or exact"));
        }
    }
    if let Some([w1, w2]) = a.widths {
        if !(w1 > 0.0 && w2 > 0.0 && w1 < 10.0 && w2 < 10.0) {
            return Err(EngineError::invalid("widths must be between 0 and 10 mm"));
        }
    }
    let (pi, ids) = ids_arg(s, a.ids.clone())?;
    let models = Arc::clone(&s.models);
    let mut changed = Vec::new();
    for id in &ids {
        let Ok(Item::View(v)) = crate::commands::item_mut(s, pi, id) else {
            continue;
        };
        let Some(mut mv) = v.model_view() else {
            continue;
        };
        if let Some(o) = &a.orientation {
            mv.orientation.clone_from(o);
        }
        if let Some(x) = a.azimuth {
            mv.azimuth = x;
            mv.orientation = "free".into();
        }
        if let Some(x) = a.elevation {
            mv.elevation = x.clamp(-90.0, 90.0);
            mv.orientation = "free".into();
        }
        if let Some(st) = &a.style {
            mv.style.clone_from(st);
        }
        if let Some(m) = &a.method {
            mv.method = (m != "auto").then(|| m.clone());
        }
        if let Some(n) = &a.nodes {
            mv.nodes = (!n.is_empty()).then(|| n.clone());
        }
        if let Some([w1, w2]) = a.widths {
            mv.widths = (w1, w2);
        }
        v.set_model_view(&mv);
        v.crop = models.fit_crop(v);
        changed.push(id.clone());
    }
    if changed.is_empty() {
        return Err(EngineError::invalid("no model view among the items"));
    }
    Ok(Outcome::changed(&changed))
}

/// Gap between the views of a projection group, sheet mm.
const GAP: f64 = 15.0;

/// Third-angle projection when the document says so (`(styles
/// (projection third))`), else first-angle.
pub fn third_angle(doc: &kdraft_doc::Document) -> bool {
    doc.styles.extra.iter().any(|v| {
        v.is("projection") && v.args().first().and_then(|a| a.atom_text()) == Some("third")
    })
}

/// The drawing set of a model without a board: on the first page front,
/// top and right views as a projection group (placement links), an
/// isometric view, overall dimensions and the projection symbol.
pub(crate) fn model_drawing_set(s: &mut Session, model: &str) -> R<Vec<Id>> {
    let pi = 0;
    let area = s.drawing_area(pi).unwrap_or(BBox {
        min: Point::new(10.0, 10.0),
        max: Point::new(400.0, 260.0),
    });
    let mv = |o: &str| ModelView {
        model: model.to_string(),
        orientation: o.into(),
        ..Default::default()
    };
    let probe = |o: &str| model_view(s, &mv(o), Point::ORIGIN, 1.0).crop;
    let (Some(f), Some(t), Some(r)) = (probe("front"), probe("top"), probe("right")) else {
        return Err(EngineError::invalid("the model has nothing to draw"));
    };
    // The projection group takes the left two thirds of the drawing area,
    // the isometric view the rest; room for labels and dimensions.
    let margin = 12.0;
    let w = f.width() + r.width();
    let h = f.height() + t.height();
    let gw = area.width() * 0.66 - 2.0 * margin - GAP;
    let gh = area.height() - 2.0 * margin - GAP - 25.0;
    let scale = kdraft_doc::choose_scale(w, h, gw, gh).unwrap_or(1.0);
    let third = third_angle(s.doc());
    let (fw, fh, tw_, th, rw) = (
        f.width() * scale,
        f.height() * scale,
        t.width() * scale,
        t.height() * scale,
        r.width() * scale,
    );
    let _ = tw_;
    // First angle: right view on the left of the front, top view below;
    // third angle: right view on the right, top view above.
    let fx = if third {
        area.min.x + margin + fw / 2.0
    } else {
        area.min.x + margin + rw + GAP + fw / 2.0
    };
    let fy = if third {
        area.min.y + margin + th + GAP + fh / 2.0
    } else {
        area.min.y + margin + 8.0 + fh / 2.0
    };
    let mut front = model_view(s, &mv("front"), Point::new(fx, fy), scale);
    front.scale = scale;
    let dy = (f.height() + t.height()) / 2.0 * scale + GAP;
    let dx = (f.width() + r.width()) / 2.0 * scale + GAP;
    // First angle: the top view below, the right view on the left;
    // third angle: top above, right on the right.
    let (ty, rx) = if third { (-dy, dx) } else { (dy, -dx) };
    let mut top = model_view(s, &mv("top"), Point::new(fx, fy + ty), scale);
    top.scale = scale;
    top.extra.push(
        Link {
            to: front.id.clone(),
            follow: vec![Follow::X, Follow::Scale],
            offset: Point::new(0.0, ty),
            extra: Vec::new(),
        }
        .to_value(),
    );
    let mut right = model_view(s, &mv("right"), Point::new(fx + rx, fy), scale);
    right.scale = scale;
    right.extra.push(
        Link {
            to: front.id.clone(),
            follow: vec![Follow::Y, Follow::Scale],
            offset: Point::new(rx, 0.0),
            extra: Vec::new(),
        }
        .to_value(),
    );
    let iso_at = Point::new(
        area.min.x + area.width() * 0.83,
        area.min.y + area.height() * 0.35,
    );
    let mut iso = model_view(s, &mv("isometric"), iso_at, scale);
    if let Some(c) = iso.crop {
        iso.scale = kdraft_doc::choose_scale(
            c.width(),
            c.height(),
            area.width() * 0.28,
            area.height() * 0.45,
        )
        .unwrap_or(scale)
        .min(scale * 2.0);
    }
    let mut ids = Vec::new();
    // Overall dimensions on the front view (width, height) and the top
    // view (depth), from the views' corners in the drawing plane.
    let dims = [
        (&front, DimensionKind::Horizontal, true),
        (&front, DimensionKind::Vertical, false),
        (&top, DimensionKind::Vertical, false),
    ];
    let mut dim_items = Vec::new();
    for (v, kind, below) in dims {
        let Some(c) = v.crop else { continue };
        let (a, b) = if kind == DimensionKind::Horizontal {
            let y = if below { c.min.y } else { c.max.y };
            (Point::new(c.min.x, y), Point::new(c.max.x, y))
        } else {
            (Point::new(c.max.x, c.min.y), Point::new(c.max.x, c.max.y))
        };
        let off = 8.0;
        let d = Dimension::new(
            kind,
            v.id.clone(),
            Anchor::ViewPoint(a),
            Some(Anchor::ViewPoint(b)),
            // Above for widths, right for heights.
            off,
        );
        dim_items.push(Item::Dimension(d));
    }
    for v in [front, top, right, iso] {
        ids.push(v.id.clone());
        s.doc_mut().pages[pi].items.push(Item::View(v));
    }
    for d in dim_items {
        if let Some(id) = d.id() {
            ids.push(id.clone());
        }
        s.doc_mut().pages[pi].items.push(d);
    }
    for g in crate::commands_model::projection_symbol(area, third) {
        ids.push(g.id().cloned().unwrap_or_else(Id::new_v4));
        s.doc_mut().pages[pi].items.push(g);
    }
    Ok(ids)
}

/// The ISO projection method symbol (truncated cone: side view and the
/// circles seen end-on), 20 x 8 mm, above the title block's left end.
pub fn projection_symbol(area: BBox, third: bool) -> Vec<Item> {
    use kdraft_doc::{Graphic, GraphicShape};
    let o = Point::new(area.max.x - 60.0, area.max.y - 48.0);
    let cone = vec![
        Point::new(o.x, o.y - 2.0),
        Point::new(o.x + 8.0, o.y - 4.0),
        Point::new(o.x + 8.0, o.y + 4.0),
        Point::new(o.x, o.y + 2.0),
    ];
    // First angle: circles to the right of the cone; third: to the left.
    let cx = if third { o.x - 6.0 } else { o.x + 14.0 };
    let g = |shape| {
        Item::Graphic(Graphic {
            id: Id::new_v4(),
            shape,
            style: None,
            extra: Vec::new(),
        })
    };
    let mut out = vec![g(GraphicShape::Polygon { points: cone })];
    for r in [2.0, 4.0] {
        out.push(g(GraphicShape::Circle {
            center: Point::new(cx, o.y),
            radius: r,
        }));
    }
    out.push(g(GraphicShape::Text {
        text: if third { "THIRD ANGLE" } else { "FIRST ANGLE" }.into(),
        at: Point::new(o.x - 2.0, o.y + 7.0),
        height: Some(1.8),
        rotation: 0.0,
        wrap: None,
    }));
    out
}

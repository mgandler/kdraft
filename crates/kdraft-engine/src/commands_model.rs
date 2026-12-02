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
            "Adds a view of a STEP model: orientation (front, back, left, right, top, bottom, isometric, dimetric, free), style (visible, hidden, shaded, shaded_edges).",
            vec![
                opt("page", T::String, "page id (default: current page)"),
                opt("model", T::String, "model source id (default: the first)"),
                opt("orientation", T::String, "front, back, left, right, top, bottom, isometric, dimetric or free"),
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
            "Changes model views: orientation, free azimuth and elevation (degrees), style, hidden-line method (auto, mesh, exact), the assembly nodes shown (paths; empty list: all), line widths.",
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

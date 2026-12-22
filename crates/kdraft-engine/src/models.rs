//! STEP models: where their cache lives, how imports run, the models a
//! session has loaded, and how model views are placed and drawn.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use kdraft_board::geom::{BBox, Point};
use kdraft_doc::modelview::{ModelSource, ModelView};
use kdraft_doc::Styles;
use kdraft_doc::{View, ViewKind};
use kdraft_render::dl::{Color, HAlign, Item, Path as DlPath, Stroke, VAlign};
use kdraft_render::view::ViewMap;
use kdraft_step::model::{Model, V3};
use kdraft_step::project::{Line2, Method, Orientation, SectionPlane, Seg2, View as Proj};
use kdraft_step::{Backend, Step, ViewRequest};

static WORKER: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Runs imports in child processes of `exe` (a kdraft program that calls
/// [`kdraft_step::worker_main`] first thing); `None`: in this process.
pub fn set_worker(exe: Option<PathBuf>) {
    if let Ok(mut g) = WORKER.write() {
        *g = exe;
    }
}

/// The STEP cache: the shared cache folder when set, else the user's
/// cache folder, else the temporary folder.
pub fn step_cache() -> PathBuf {
    crate::pipeline::cache_root()
        .or_else(|| kdraft_source::settings::user_cache_dir(&kdraft_source::SystemEnvironment))
        .unwrap_or_else(|| std::env::temp_dir().join("kdraft-cache"))
}

static PROGRESS: Mutex<Option<String>> = Mutex::new(None);

/// What a running STEP import or view is doing (for a status line).
pub fn progress() -> Option<String> {
    PROGRESS.lock().ok().and_then(|g| g.clone())
}

fn set_progress(p: Option<&str>) {
    if let Ok(mut g) = PROGRESS.lock() {
        *g = p.map(str::to_string);
    }
}

thread_local! {
    /// The cancel flag of the job this thread is running, if any: a
    /// background worker sets it around a job so that a cut whose view
    /// has gone stops instead of running to the end.
    static CANCEL: std::cell::RefCell<Option<kdraft_step::Cancel>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` with `c` as this thread's cancel flag (nested calls keep
/// the outer one once `f` returns).
pub fn with_cancel<T>(c: kdraft_step::Cancel, f: impl FnOnce() -> T) -> T {
    let before = CANCEL.with(|g| g.borrow_mut().replace(c));
    let r = f();
    CANCEL.with(|g| *g.borrow_mut() = before);
    r
}

/// This thread's cancel flag.
pub fn cancel_flag() -> Option<kdraft_step::Cancel> {
    CANCEL.with(|g| g.borrow().clone())
}

/// Whether this thread's work has been cancelled.
pub fn cancelled() -> bool {
    cancel_flag().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
}

/// STEP access as configured, with this thread's cancel flag.
pub fn step() -> Step {
    let backend = match WORKER.read().ok().and_then(|g| g.clone()) {
        Some(exe) => Backend::Child(exe),
        None => Backend::InProcess,
    };
    Step::new(step_cache(), backend).with_cancel(cancel_flag())
}

/// Whether a path names a STEP file (`.step`, `.stp`).
pub fn is_step_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
}

/// A model read for a session.
#[derive(Debug)]
pub struct Loaded {
    pub source: ModelSource,
    pub path: PathBuf,
    pub model: Arc<Model>,
    /// Cache key of the model (file hash and import parameters).
    pub key: String,
}

/// The models of a session, and the errors of those that did not load.
#[derive(Debug, Default)]
pub struct ModelSet {
    pub loaded: HashMap<String, Arc<Loaded>>,
    pub errors: HashMap<String, String>,
    /// Content boxes in view coordinates, per model, orientation and nodes.
    boxes: Mutex<HashMap<String, Option<[f64; 4]>>>,
    /// Section views resolved against their parents, by view id.
    pub sections: RwLock<HashMap<String, ResolvedSection>>,
}

/// A section view's plane and orientation, worked out from its parent.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSection {
    pub parent: String,
    pub plane: SectionPlane,
    /// The section view's up direction (in the plane).
    pub up: V3,
    pub letter: String,
    /// Parts (indices) drawn whole.
    pub excluded: Vec<usize>,
    /// Hatch spacing on paper, mm.
    pub hatch: f64,
    /// The cutting line in the parent's drawing plane (offset applied)
    /// and the viewing direction there.
    pub line: ([f64; 2], [f64; 2]),
    pub normal2: [f64; 2],
    /// The section's own cutting-line colour; `None` follows the
    /// document. Appearance only: it is left out of [`same_cut`].
    pub color: Option<kdraft_doc::style::Rgba>,
}

impl ResolvedSection {
    pub fn proj(&self) -> Proj {
        kdraft_step::project::section_view(&self.plane, self.up)
    }

    /// Whether two resolutions cut the same: everything but the colour
    /// of the mark, which changes no geometry and must not refit a crop
    /// or ask for a new cut.
    pub fn same_cut(&self, o: &ResolvedSection) -> bool {
        ResolvedSection {
            color: o.color,
            ..self.clone()
        } == *o
    }
}

/// Resolves a section definition against its parent's orientation: the
/// plane holds the cutting line and the parent's viewing direction; it is
/// seen along its normal; the section view's up is chosen so that the
/// cutting line keeps its direction on paper (like an adjacent
/// orthographic view).
pub fn resolve_section(
    sec: &kdraft_doc::modelview::Section,
    parent: &Proj,
    m: &Model,
    parent_mv: &ModelView,
) -> ResolvedSection {
    use kdraft_step::model::{add3, scale3};
    let [u, v, w] = parent.basis;
    let (a, b) = sec.line();
    let n2 = sec.normal2();
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = (dx * dx + dy * dy).sqrt().max(1e-12);
    let l2 = [dx / l, dy / l];
    let in3 = |p: [f64; 2]| add3(scale3(u, p[0]), scale3(v, p[1]));
    let lv = in3(l2);
    let d = in3(n2);
    // Sheet up of the section view: the component of (0, 1) along the
    // line keeps the line's 3D direction, the one along the viewing
    // direction becomes the parent's depth.
    let up = add3(scale3(lv, l2[1]), scale3(w, n2[1]));
    let up = if kdraft_step::model::dot(up, up) < 1e-12 {
        w
    } else {
        up
    };
    let excluded = m
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            sec.exclude
                .iter()
                .any(|p| m.path(*i) == *p || m.path(*i).starts_with(&format!("{p}/")))
        })
        .filter_map(|(_, n)| n.part)
        .collect();
    let _ = parent_mv;
    ResolvedSection {
        parent: sec.parent.clone(),
        plane: SectionPlane {
            origin: in3(a),
            normal: d,
        },
        up,
        letter: sec.letter.clone(),
        excluded,
        hatch: sec.hatch,
        line: (a, b),
        normal2: n2,
        color: sec.color,
    }
}

impl ModelSet {
    /// Reads every model source of a document (relative to `dir`).
    pub fn load(sources: &[ModelSource], dir: &Path) -> ModelSet {
        let step = step();
        let mut set = ModelSet::default();
        for m in sources {
            let path = dir.join(m.file.replace('\\', "/"));
            let r = step.import(&path, &mut |p| set_progress(Some(p)));
            set_progress(None);
            match r {
                Ok((model, key)) => {
                    set.loaded.insert(
                        m.id.clone(),
                        Arc::new(Loaded {
                            source: m.clone(),
                            path,
                            model: Arc::new(model),
                            key,
                        }),
                    );
                }
                Err(e) => {
                    set.errors.insert(m.id.clone(), e.to_string());
                }
            }
        }
        set
    }

    pub fn get(&self, id: &str) -> Option<&Arc<Loaded>> {
        self.loaded.get(id)
    }

    /// Works out every section view of `doc` again (after an edit);
    /// returns the section views whose crop should be refitted.
    pub fn refresh_sections(&self, doc: &kdraft_doc::Document) -> Vec<kdraft_doc::Id> {
        let views: Vec<&View> = doc.pages.iter().flat_map(|p| p.views()).collect();
        let mut map = HashMap::new();
        for v in &views {
            let Some(sec) = v.section() else { continue };
            let Some(parent) = views.iter().find(|p| p.id.0 == sec.parent) else {
                continue;
            };
            let Some((l, pmv, _)) = self.view_of(parent) else {
                continue;
            };
            let Some(pp) = self.proj_of(parent, &pmv) else {
                continue;
            };
            map.insert(v.id.0.clone(), resolve_section(&sec, &pp, &l.model, &pmv));
        }
        let mut changed = Vec::new();
        if let Ok(mut g) = self.sections.write() {
            for (id, r) in &map {
                if !g.get(id).is_some_and(|p| p.same_cut(r)) {
                    changed.push(kdraft_doc::Id(id.clone()));
                }
            }
            *g = map;
        }
        changed
    }

    pub fn section_of(&self, v: &View) -> Option<ResolvedSection> {
        self.sections.read().ok()?.get(&v.id.0).cloned()
    }

    /// Sections whose parent is `v`.
    pub fn sections_of(&self, v: &View) -> Vec<ResolvedSection> {
        let mut out: Vec<ResolvedSection> = self
            .sections
            .read()
            .map(|g| g.values().filter(|s| s.parent == v.id.0).cloned().collect())
            .unwrap_or_default();
        out.sort_by(|a, b| a.letter.cmp(&b.letter));
        out
    }

    /// The projection of a model view: its orientation, or for a section
    /// view the one worked out from its parent.
    pub fn proj_of(&self, v: &View, mv: &ModelView) -> Option<Proj> {
        if mv.orientation == "section" {
            return self.section_of(v).map(|s| s.proj());
        }
        Some(Proj::of(orientation(mv)))
    }

    /// The model, options and leaf nodes of a model view.
    pub fn view_of(&self, v: &View) -> Option<(Arc<Loaded>, ModelView, Vec<usize>)> {
        if v.kind != ViewKind::Model {
            return None;
        }
        let mv = v.model_view()?;
        let l = self.loaded.get(&mv.model)?.clone();
        let nodes = shown_leaves(&l.model, &mv);
        Some((l, mv, nodes))
    }

    /// The view's content box in view coordinates (x right, y up, mm at
    /// 1:1): min x, min y, max x, max y.
    fn content(
        &self,
        l: &Loaded,
        mv: &ModelView,
        nodes: &[usize],
        p: &Proj,
        cut: Option<&SectionPlane>,
    ) -> Option<[f64; 4]> {
        let key = format!("{}|{:?}|{:?}|{:?}", l.key, p, mv.nodes, cut);
        if let Some(b) = self.boxes.lock().ok().and_then(|g| g.get(&key).copied()) {
            return b;
        }
        // Sections: what lies beyond the plane, and where triangle edges
        // cross it.
        let side = |q: V3| match cut {
            Some(c) => kdraft_step::model::dot(kdraft_step::model::sub(q, c.origin), c.normal),
            None => 1.0,
        };
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for n in nodes {
            let Some(part) = l.model.nodes[*n].part.and_then(|i| l.model.parts.get(i)) else {
                continue;
            };
            let pos = |i: u32| {
                let q = part.positions[i as usize];
                [f64::from(q[0]), f64::from(q[1]), f64::from(q[2])]
            };
            let mut add = |q: V3| {
                let (xy, _) = p.project(q);
                b = [
                    b[0].min(xy[0]),
                    b[1].min(xy[1]),
                    b[2].max(xy[0]),
                    b[3].max(xy[1]),
                ];
            };
            if cut.is_none() {
                for q in &part.positions {
                    add([f64::from(q[0]), f64::from(q[1]), f64::from(q[2])]);
                }
                continue;
            }
            for t in &part.triangles {
                for k in 0..3 {
                    let (qa, qb) = (pos(t[k]), pos(t[(k + 1) % 3]));
                    let (sa, sb) = (side(qa), side(qb));
                    if sa >= 0.0 {
                        add(qa);
                    }
                    if (sa < 0.0) != (sb < 0.0) {
                        let f = sa / (sa - sb);
                        add(kdraft_step::model::add3(
                            qa,
                            kdraft_step::model::scale3(kdraft_step::model::sub(qb, qa), f),
                        ));
                    }
                }
            }
        }
        let r = (b[0] <= b[2]).then_some(b);
        if let Ok(mut g) = self.boxes.lock() {
            g.insert(key, r);
        }
        r
    }

    /// The drawing-plane box a model view shows, in the view's board-like
    /// coordinates (x right, y down, mm): kept as the view's crop so that
    /// placement, frames, links and dimensions work as for board views.
    pub fn fit_crop(&self, v: &View) -> Option<BBox> {
        let (l, mv, nodes) = self.view_of(v)?;
        let p = self.proj_of(v, &mv)?;
        let cut = self.section_of(v).map(|s| s.plane);
        let b = self.content(&l, &mv, &nodes, &p, cut.as_ref())?;
        Some(BBox {
            min: Point::new(b[0], -b[3]),
            max: Point::new(b[2], -b[1]),
        })
    }

    /// Sheet transform of a model view.
    pub fn transform(&self, v: &View) -> Option<SheetMap> {
        let (_, mv, _) = self.view_of(v)?;
        let crop = match v.crop {
            Some(c) => c,
            None => self.fit_crop(v)?,
        };
        Some(SheetMap {
            map: ViewMap::new(v, crop),
            proj: self.proj_of(v, &mv)?,
            crop,
        })
    }
}

/// From a model view's drawing coordinates (x right, y up) to the sheet.
#[derive(Debug, Clone)]
pub struct SheetMap {
    pub map: ViewMap,
    pub proj: Proj,
    pub crop: BBox,
}

impl SheetMap {
    pub fn to_sheet(&self, p: [f64; 2]) -> Point {
        self.map.point(Point::new(p[0], -p[1]))
    }

    /// The board-like point of a drawing point (for anchors).
    pub fn plane(p: [f64; 2]) -> Point {
        Point::new(p[0], -p[1])
    }

    pub fn model_to_sheet(&self, p: V3) -> Point {
        self.to_sheet(self.proj.project(p).0)
    }
}

pub fn orientation(mv: &ModelView) -> Orientation {
    if mv.orientation == "free" {
        Orientation::Free {
            azimuth: mv.azimuth,
            elevation: mv.elevation,
        }
    } else {
        Orientation::parse(&mv.orientation).unwrap_or(Orientation::Isometric)
    }
}

/// Leaf nodes shown: those under the listed paths, else all.
pub fn shown_leaves(m: &Model, mv: &ModelView) -> Vec<usize> {
    let all: Vec<usize> = (0..m.nodes.len())
        .filter(|n| m.nodes[*n].part.is_some())
        .collect();
    match &mv.nodes {
        None => all,
        Some(paths) => {
            let mut out: Vec<usize> = Vec::new();
            for (i, _) in m.nodes.iter().enumerate() {
                if paths.contains(&m.path(i)) {
                    out.extend(m.leaves(i));
                }
            }
            out.sort_unstable();
            out.dedup();
            out
        }
    }
}

fn method_of(mv: &ModelView) -> Option<Method> {
    match mv.method.as_deref() {
        Some("mesh") => Some(Method::Mesh),
        Some("exact") => Some(Method::Exact),
        _ => None,
    }
}

/// Lines of a view and the removal used.
type Lines = Arc<(Vec<Line2>, Method)>;
static LINES: Mutex<Option<HashMap<String, Lines>>> = Mutex::new(None);

fn cached_lines(key: &str) -> Option<Lines> {
    LINES.lock().ok()?.as_ref()?.get(key).cloned()
}

fn keep_lines(key: String, v: Lines) {
    if let Ok(mut g) = LINES.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 64 {
            m.clear();
        }
        m.insert(key, v);
    }
}

/// The lines of a model view (memory cache, disk cache, else computed).
pub fn view_lines(l: &Loaded, mv: &ModelView, nodes: &[usize]) -> Result<Lines, String> {
    let req = ViewRequest {
        nodes: nodes.to_vec(),
        orientation: orientation(mv),
        method: method_of(mv),
    };
    let key = format!("{}|{:?}", l.key, req);
    if let Some(c) = cached_lines(&key) {
        return Ok(c);
    }
    let r = step()
        .lines(&l.path, &l.model, &l.key, &req, &mut |p| {
            set_progress(Some(p))
        })
        .map_err(|e| e.to_string());
    set_progress(None);
    let r = Arc::new(r?);
    keep_lines(key, Arc::clone(&r));
    Ok(r)
}

/// Draws model views for the renderer.
#[derive(Debug)]
pub struct Drawer {
    pub set: Arc<ModelSet>,
}

fn path_of(seg: &Seg2, m: &SheetMap) -> DlPath {
    match seg {
        Seg2::Poly(p) => {
            let pts: Vec<Point> = p.iter().map(|q| m.to_sheet(*q)).collect();
            DlPath::polyline(&pts, false)
        }
        Seg2::Arc { c, r, a0, a1 } => {
            // Sheet y points down: the angles change sign; rotation adds.
            let cc = m.to_sheet(*c);
            let rr = r * m.map.scale;
            let start = -a0 - m.map.rotation.to_radians();
            let sweep = -(a1 - a0);
            let mut p = DlPath::new();
            p.move_to(Point::new(cc.x + rr * start.cos(), cc.y + rr * start.sin()));
            p.arc_cubics(cc, rr, start, sweep);
            p
        }
    }
}

impl kdraft_render::page::ModelDrawer for Drawer {
    fn draw(&self, v: &View, styles: &Styles) -> (Vec<Item>, Vec<String>) {
        let Some((l, mv, nodes)) = self.set.view_of(v) else {
            let id = v.model_view().map(|m| m.model).unwrap_or_default();
            let why = self
                .set
                .errors
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("model {id} is not loaded"));
            return (
                placeholder(v, &why, styles),
                vec![format!("model view: {why}")],
            );
        };
        let Some(map) = self.set.transform(v) else {
            return (Vec::new(), vec!["model view: nothing to draw".into()]);
        };
        let mut out = Vec::new();
        let mut warnings = Vec::new();
        let ink = Color::BLACK;
        let mut method_used = None;
        if let Some(sec) = self.set.section_of(v) {
            // A section draws its own shaded picture, of what lies beyond
            // the plane; the whole model's would show through its gaps.
            let (o, w) = draw_section(&l, v, &mv, &nodes, &sec, &map, styles, v.scale);
            out.extend(o);
            warnings.extend(w);
            out.extend(cutting_lines(&self.set, v, &map, styles).0);
            return (out, warnings);
        }
        if mv.shaded() {
            if let Some(img) = shaded(&l.model, &nodes, &map) {
                out.push(Item::Image(img));
            }
        }
        if mv.lines() {
            match view_lines(&l, &mv, &nodes) {
                Ok(r) => {
                    method_used = Some(r.1);
                    let (vis_w, hid_w) = mv.widths;
                    for line in &r.0 {
                        if !line.visible && !mv.shows_hidden() {
                            continue;
                        }
                        let stroke = if line.visible {
                            Stroke::solid(vis_w, ink)
                        } else {
                            let mut s = Stroke::solid(hid_w, ink);
                            s.dash = Some(vec![hid_w * 8.0, hid_w * 5.0]);
                            s
                        };
                        out.push(Item::stroked(path_of(&line.seg, &map), stroke));
                    }
                }
                Err(e) => warnings.push(format!("model view: {e}")),
            }
        }
        let (cuts, cut_box) = cutting_lines(&self.set, v, &map, styles);
        // Label: what and how, below the cutting lines' letters.
        if let Some(mut b) = Some(map.map.frame) {
            if let Some(c) = cut_box {
                b.max.y = b.max.y.max(c.max.y + 0.5);
            }
            let how = match method_used {
                Some(Method::Exact) => ", exact hidden lines",
                Some(Method::Mesh) => ", hidden lines from the mesh",
                None => "",
            };
            let label = format!(
                "{}{}  {}{how}",
                kdraft_doc::modelview::orientation_label(&mv.orientation),
                crate::bounds::mirrored_label(v),
                kdraft_render::view::scale_label(v.scale)
            );
            if let Some(at) = kdraft_render::view::label_at(
                v,
                Point::new(b.center().x, b.max.y + kdraft_render::view::LABEL_GAP),
            ) {
                out.push(kdraft_render::page::text(
                    &label,
                    at,
                    styles.text_height,
                    HAlign::Center,
                    VAlign::Top,
                ));
            }
        }
        out.extend(cuts);
        (out, warnings)
    }
}

/// The section of a section view (memory cache, disk cache, else cut by
/// the kernel in the worker).
pub fn section_result(
    l: &Loaded,
    nodes: &[usize],
    sec: &ResolvedSection,
) -> Result<Arc<kdraft_step::project::SectionResult>, String> {
    static SECTIONS: Mutex<Option<HashMap<String, Arc<kdraft_step::project::SectionResult>>>> =
        Mutex::new(None);
    let parts: Vec<usize> = nodes
        .iter()
        .filter_map(|n| l.model.nodes[*n].part)
        .collect();
    let req = kdraft_step::project::SectionRequest {
        plane: sec.plane,
        parts,
        excluded: sec.excluded.clone(),
        fail: Vec::new(),
    };
    let key = format!("{}|{:?}|{:?}", l.key, req, sec.up);
    if let Some(r) = SECTIONS
        .lock()
        .ok()
        .and_then(|g| g.as_ref()?.get(&key).cloned())
    {
        return Ok(r);
    }
    let r = step()
        .section(&l.path, &l.key, &req, sec.up, &mut |p| set_progress(Some(p)))
        .map_err(|e| match e {
            kdraft_step::StepError::Timeout { secs, .. } => format!(
                "section views need the exact path; this model is too large (stopped after {secs} s)"
            ),
            e => e.to_string(),
        });
    set_progress(None);
    let r = Arc::new(r?);
    if let Ok(mut g) = SECTIONS.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        if m.len() > 32 {
            m.clear();
        }
        m.insert(key, Arc::clone(&r));
    }
    Ok(r)
}

/// A section view: shaded picture (shaded styles), cut faces filled
/// (shaded styles) and hatched, the visible (and hidden) lines of what
/// remains, the label "SECTION A-A".
#[allow(clippy::too_many_arguments)]
fn draw_section(
    l: &Loaded,
    v: &View,
    mv: &ModelView,
    nodes: &[usize],
    sec: &ResolvedSection,
    map: &SheetMap,
    styles: &Styles,
    scale: f64,
) -> (Vec<Item>, Vec<String>) {
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    let ink = Color::BLACK;
    match section_result(l, nodes, sec) {
        Ok(r) => {
            if mv.shaded() {
                if let Some(img) = shaded_cut(&l.model, nodes, map, &sec.plane) {
                    out.push(Item::Image(img));
                }
            }
            let (vis_w, hid_w) = mv.widths;
            // Cut faces: fill (shaded), hatch, then the outline wide.
            for f in &r.faces {
                let loops: Vec<Vec<Point>> = f
                    .loops
                    .iter()
                    .map(|lp| lp.iter().map(|p| map.to_sheet(*p)).collect())
                    .collect();
                if mv.shaded() {
                    let node = l.model.nodes.iter().position(|n| n.part == Some(f.part));
                    let c = node
                        .and_then(|n| l.model.color_of(n))
                        .unwrap_or([0.75, 0.75, 0.78]);
                    let mut path = DlPath::new();
                    for lp in &loops {
                        path.cmds.extend(DlPath::polyline(lp, true).cmds);
                    }
                    let ch = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
                    out.push(Item::Path(kdraft_render::dl::PathItem {
                        path,
                        stroke: None,
                        fill: Some(kdraft_render::dl::Fill {
                            color: Color::rgb(ch(c[0]), ch(c[1]), ch(c[2])),
                            even_odd: true,
                        }),
                    }));
                }
                let (angle, factor) = kdraft_render::hatch::pattern(f.part);
                let rot = map.map.rotation;
                for (a, b) in kdraft_render::hatch::hatch(&loops, angle + rot, sec.hatch * factor) {
                    out.push(Item::stroked(
                        DlPath::line(a, b),
                        Stroke::solid(hid_w.min(0.18), ink),
                    ));
                }
                for lp in &loops {
                    out.push(Item::stroked(
                        DlPath::polyline(lp, true),
                        Stroke::solid(vis_w, ink),
                    ));
                }
            }
            if mv.lines() {
                for line in &r.lines {
                    if !line.visible && !mv.shows_hidden() {
                        continue;
                    }
                    let stroke = if line.visible {
                        Stroke::solid(vis_w, ink)
                    } else {
                        let mut s = Stroke::solid(hid_w, ink);
                        s.dash = Some(vec![hid_w * 8.0, hid_w * 5.0]);
                        s
                    };
                    out.push(Item::stroked(path_of(&line.seg, map), stroke));
                }
            }
            for w in &r.warnings {
                // "part 3: ..." -> the part's name.
                let named = match w.strip_prefix("part ").and_then(|x| x.split_once(':')) {
                    Some((i, rest)) => {
                        let i: usize = i.parse().unwrap_or(usize::MAX);
                        let name = l
                            .model
                            .nodes
                            .iter()
                            .position(|n| n.part == Some(i))
                            .map(|n| l.model.path(n))
                            .unwrap_or_else(|| format!("part {i}"));
                        format!("section {}: {name}:{rest}", sec.letter)
                    }
                    None => format!("section {}: {w}", sec.letter),
                };
                warnings.push(named);
            }
        }
        Err(e) => {
            out.push(kdraft_render::page::text(
                &e,
                map.map.frame.center(),
                styles.text_height,
                HAlign::Center,
                VAlign::Center,
            ));
            warnings.push(format!("section {}: {e}", sec.letter));
        }
    }
    let b = map.map.frame;
    if let Some(at) = kdraft_render::view::label_at(
        v,
        Point::new(b.center().x, b.max.y + kdraft_render::view::LABEL_GAP),
    ) {
        out.push(kdraft_render::page::text(
            &format!(
                "SECTION {0}-{0}  {1}",
                sec.letter,
                kdraft_render::view::scale_label(scale)
            ),
            at,
            styles.text_height,
            HAlign::Center,
            VAlign::Top,
        ));
    }
    (out, warnings)
}

/// The cutting lines of the sections of `v` (ISO 128-44 style): a narrow
/// long-dash dotted line, wide at its ends and where it turns, arrows in
/// the viewing direction, the letter at both ends.
fn cutting_lines(
    set: &ModelSet,
    v: &View,
    map: &SheetMap,
    styles: &Styles,
) -> (Vec<Item>, Option<BBox>) {
    let mut out = Vec::new();
    let mut pts: Vec<Point> = Vec::new();
    for sec in set.sections_of(v) {
        // The whole mark takes the colour: line, wide ends, arrows and
        // letters. A model view has no layers, so no layer palette
        // touches it.
        let ink = kdraft_render::graphic::color(sec.color.unwrap_or(styles.section_color), 100.0);
        let (a, b) = (map.to_sheet(sec.line.0), map.to_sheet(sec.line.1));
        let len = a.dist(b);
        if len < 1e-6 {
            continue;
        }
        let u = Point::new((b.x - a.x) / len, (b.y - a.y) / len);
        // Viewing direction on the sheet.
        let n0 = map.to_sheet(sec.line.0);
        let n1 = map.to_sheet([
            sec.line.0[0] + sec.normal2[0],
            sec.line.0[1] + sec.normal2[1],
        ]);
        let nl = n0.dist(n1).max(1e-12);
        let n = Point::new((n1.x - n0.x) / nl, (n1.y - n0.y) / nl);
        let mut thin = Stroke::solid(0.18, ink);
        thin.dash = Some(vec![12.0, 2.0, 0.5, 2.0]);
        out.push(Item::stroked(DlPath::line(a, b), thin));
        let wide = 0.7;
        let end = 5.0f64.min(len / 3.0);
        for (p, dir) in [(a, u), (b, Point::new(-u.x, -u.y))] {
            let q = Point::new(p.x + dir.x * end, p.y + dir.y * end);
            out.push(Item::stroked(DlPath::line(p, q), Stroke::solid(wide, ink)));
            // Arrow at the outer end, pointing in the viewing direction.
            let tail = Point::new(p.x + dir.x * 1.5, p.y + dir.y * 1.5);
            let tip = Point::new(tail.x + n.x * 6.0, tail.y + n.y * 6.0);
            out.push(Item::stroked(
                DlPath::line(tail, tip),
                Stroke::solid(0.35, ink),
            ));
            let back = Point::new(tip.x - n.x * 2.5, tip.y - n.y * 2.5);
            let side = Point::new(-n.y * 0.9, n.x * 0.9);
            let head = vec![
                tip,
                Point::new(back.x + side.x, back.y + side.y),
                Point::new(back.x - side.x, back.y - side.y),
            ];
            out.push(Item::filled(DlPath::polyline(&head, true), ink));
            // The letter beyond the arrow's tip, outside the line's end.
            let h = styles.text_height * 1.4;
            let at = Point::new(
                tip.x + n.x * h * 0.6 - dir.x * h * 0.6,
                tip.y + n.y * h * 0.6 - dir.y * h * 0.6,
            );
            pts.extend([
                p,
                tip,
                Point::new(at.x - h, at.y - h),
                Point::new(at.x + h, at.y + h),
            ]);
            let mut letter = kdraft_render::page::text(
                &sec.letter,
                at,
                styles.text_height * 1.4,
                HAlign::Center,
                VAlign::Center,
            );
            // The letters belong to the mark, so they take its colour
            // too: a black letter beside a coloured line reads as a bug.
            if let Item::Text(t) = &mut letter {
                t.color = ink;
            }
            out.push(letter);
        }
    }
    (out, BBox::from_points(pts))
}

/// The shaded picture of a section: the parts beyond the plane only
/// (triangles wholly in front of it are left out).
fn shaded_cut(
    m: &Model,
    nodes: &[usize],
    map: &SheetMap,
    plane: &SectionPlane,
) -> Option<kdraft_render::dl::ImageItem> {
    let mut clipped = m.clone();
    for p in &mut clipped.parts {
        let side = |i: u32| {
            let q = p.positions[i as usize];
            kdraft_step::model::dot(
                kdraft_step::model::sub(
                    [f64::from(q[0]), f64::from(q[1]), f64::from(q[2])],
                    plane.origin,
                ),
                plane.normal,
            )
        };
        let kept: Vec<[u32; 3]> = p
            .triangles
            .iter()
            .filter(|t| t.iter().all(|i| side(*i) >= -1e-6))
            .copied()
            .collect();
        p.triangles = kept;
    }
    shaded(&clipped, nodes, map)
}

fn placeholder(v: &View, why: &str, styles: &Styles) -> Vec<Item> {
    let b = BBox {
        min: Point::new(v.at.x - 30.0, v.at.y - 20.0),
        max: Point::new(v.at.x + 30.0, v.at.y + 20.0),
    };
    let mut s = Stroke::solid(0.2, Color::BLACK);
    s.dash = Some(vec![1.0, 1.0]);
    vec![
        Item::stroked(DlPath::rect(&b), s),
        kdraft_render::page::text(
            why,
            v.at,
            styles.text_height,
            HAlign::Center,
            VAlign::Center,
        ),
    ]
}

/// A shaded picture of the shown parts: flat shading, part colours,
/// a depth buffer; about 10 pixels per sheet mm, at most 3000 a side.
fn shaded(m: &Model, nodes: &[usize], map: &SheetMap) -> Option<kdraft_render::dl::ImageItem> {
    let c = map.crop;
    let scale = map.map.scale;
    let (wmm, hmm) = (c.width() * scale, c.height() * scale);
    let k = 10.0f64.min(3000.0 / wmm.max(hmm).max(1e-3));
    let (w, h) = (
        ((wmm * k).ceil() as usize).max(2),
        ((hmm * k).ceil() as usize).max(2),
    );
    let mut px = vec![[0u8; 4]; w * h];
    let mut zb = vec![f64::NEG_INFINITY; w * h];
    let light = kdraft_step::model::norm([0.3, 0.5, 1.0]);
    let [u, vv, ww] = map.proj.basis;
    // Pixels of the unrotated picture of the crop box.
    let to_px = |xy: [f64; 2]| {
        [
            (xy[0] - c.min.x) * scale * k,
            (-xy[1] - c.min.y) * scale * k,
        ]
    };
    for n in nodes {
        let node = &m.nodes[*n];
        let Some(part) = node.part.and_then(|i| m.parts.get(i)) else {
            continue;
        };
        let base = m.color_of(*n).unwrap_or([0.75, 0.75, 0.78]);
        let pos: Vec<(V3, [f64; 2], f64)> = part
            .positions
            .iter()
            .map(|q| {
                let p = [f64::from(q[0]), f64::from(q[1]), f64::from(q[2])];
                let (xy, z) = map.proj.project(p);
                (p, to_px(xy), z)
            })
            .collect();
        for t in &part.triangles {
            let [a, b, c] = [
                &pos[t[0] as usize],
                &pos[t[1] as usize],
                &pos[t[2] as usize],
            ];
            let nrm = kdraft_step::model::norm(kdraft_step::model::cross(
                kdraft_step::model::sub(b.0, a.0),
                kdraft_step::model::sub(c.0, a.0),
            ));
            let nv = [
                kdraft_step::model::dot(nrm, u),
                kdraft_step::model::dot(nrm, vv),
                kdraft_step::model::dot(nrm, ww),
            ];
            let shade = 0.35 + 0.65 * kdraft_step::model::dot(nv, light).abs();
            let ch = |x: f32| (f64::from(x) * shade * 255.0).clamp(0.0, 255.0) as u8;
            let col = [ch(base[0]), ch(base[1]), ch(base[2]), 255];
            fill_tri(
                [a.1, b.1, c.1],
                [a.2, b.2, c.2],
                w,
                h,
                &mut zb,
                &mut px,
                col,
            );
        }
    }
    let rgba: Vec<u8> = px.into_iter().flatten().collect();
    let png = kdraft_render::raster::encode_png_rgba(rgba, w as u32, h as u32).ok()?;
    // Unrotated views only get the picture in place; rotated ones get the
    // picture's box (the sheet image item has no rotation).
    let b = map.map.board_to_sheet.apply_bbox(&c);
    kdraft_render::dl::ImageItem::from_png(Arc::new(png), b)
}

#[allow(clippy::too_many_arguments)]
fn fill_tri(
    p: [[f64; 2]; 3],
    z: [f64; 3],
    w: usize,
    h: usize,
    zb: &mut [f64],
    px: &mut [[u8; 4]],
    col: [u8; 4],
) {
    let minx = p
        .iter()
        .map(|q| q[0])
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as usize;
    let maxx = p
        .iter()
        .map(|q| q[0])
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(w as f64 - 1.0);
    let miny = p
        .iter()
        .map(|q| q[1])
        .fold(f64::INFINITY, f64::min)
        .floor()
        .max(0.0) as usize;
    let maxy = p
        .iter()
        .map(|q| q[1])
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        .min(h as f64 - 1.0);
    if maxx < 0.0 || maxy < 0.0 {
        return;
    }
    let (maxx, maxy) = (maxx as usize, maxy as usize);
    let [a, b, c] = p;
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if det.abs() < 1e-12 {
        return;
    }
    for y in miny..=maxy {
        for x in minx..=maxx {
            let q = [x as f64 + 0.5, y as f64 + 0.5];
            let l1 = ((b[1] - c[1]) * (q[0] - c[0]) + (c[0] - b[0]) * (q[1] - c[1])) / det;
            let l2 = ((c[1] - a[1]) * (q[0] - c[0]) + (a[0] - c[0]) * (q[1] - c[1])) / det;
            let l3 = 1.0 - l1 - l2;
            if l1 < 0.0 || l2 < 0.0 || l3 < 0.0 {
                continue;
            }
            let d = l1 * z[0] + l2 * z[1] + l3 * z[2];
            let i = y * w + x;
            if d > zb[i] {
                zb[i] = d;
                px[i] = col;
            }
        }
    }
}

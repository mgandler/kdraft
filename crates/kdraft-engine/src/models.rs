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
use kdraft_step::project::{Line2, Method, Orientation, Seg2, View as Proj};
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

/// STEP access as configured.
pub fn step() -> Step {
    let backend = match WORKER.read().ok().and_then(|g| g.clone()) {
        Some(exe) => Backend::Child(exe),
        None => Backend::InProcess,
    };
    Step::new(step_cache(), backend)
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
    fn content(&self, l: &Loaded, mv: &ModelView, nodes: &[usize]) -> Option<[f64; 4]> {
        let o = orientation(mv);
        let key = format!("{}|{:?}|{:?}", l.key, o, mv.nodes);
        if let Some(b) = self.boxes.lock().ok().and_then(|g| g.get(&key).copied()) {
            return b;
        }
        let p = Proj::of(o);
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
            for q in &part.positions {
                let (xy, _) = p.project([f64::from(q[0]), f64::from(q[1]), f64::from(q[2])]);
                b = [
                    b[0].min(xy[0]),
                    b[1].min(xy[1]),
                    b[2].max(xy[0]),
                    b[3].max(xy[1]),
                ];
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
        let b = self.content(&l, &mv, &nodes)?;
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
            proj: Proj::of(orientation(&mv)),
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
        if mv.shaded() {
            if let Some(img) = shaded(&l.model, &nodes, &map) {
                out.push(Item::Image(img));
            }
        }
        let mut method_used = None;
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
        // Label: what and how.
        if let Some(b) = Some(map.map.frame) {
            let how = match method_used {
                Some(Method::Exact) => ", exact hidden lines",
                Some(Method::Mesh) => ", hidden lines from the mesh",
                None => "",
            };
            let label = format!(
                "{}  {}{how}",
                mv.orientation.to_uppercase(),
                kdraft_render::view::scale_label(v.scale)
            );
            out.push(kdraft_render::page::text(
                &label,
                Point::new(b.center().x, b.max.y + 1.5),
                styles.text_height,
                HAlign::Center,
                VAlign::Top,
            ));
        }
        (out, warnings)
    }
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

//! OpenCascade (occt-wasm, run by wasmtime) as kdraft's [`ModelKernel`]:
//! the compiled module cached on disk, STEP import with the assembly tree
//! (XCAF) walked next to the imported shape, tessellation, B-rep edges
//! with their exact curves, and exact hidden-line removal.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use occt_wasm::wasmtime::{Engine, Module, StoreLimitsBuilder};
use occt_wasm::{CurveGeometry, DocumentHandle, OcctError, OcctKernel, ShapeHandle};

use crate::model::{dot, sub};
use crate::model::{Box3, Curve, Edge, Model, Node, Part, IDENTITY};
use crate::project::{CutFace, Line2, SectionPlane, SectionRequest, SectionResult, Seg2, View};
use crate::{ImportParams, ModelKernel, StepError};

/// What the cached module's file name is made of: the pinned occt-wasm
/// version (it fixes the embedded WebAssembly), the target and the
/// engine's compatibility hash (which covers wasmtime's version and the
/// compiler settings).
fn module_name(engine: &Engine) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    engine.precompile_compatibility_hash().hash(&mut h);
    let key = format!(
        "occt-wasm 8.2.1|{}-{}|{:016x}",
        std::env::consts::ARCH,
        std::env::consts::OS,
        h.finish()
    );
    format!(
        "occt-{}",
        &blake3::hash(key.as_bytes()).to_hex().as_str()[..24]
    )
}

/// The compiled module: from the cache when its recorded hash matches,
/// else compiled (20-60 s) and written to the cache.
pub fn load_module(
    cache: &Path,
    progress: &mut dyn FnMut(&str),
) -> Result<(Engine, Module), StepError> {
    let engine = Engine::new(&OcctKernel::engine_config()).map_err(|e| StepError::Kernel {
        file: "kernel".into(),
        msg: e.to_string(),
    })?;
    let dir = cache.join("step");
    let name = module_name(&engine);
    let file = dir.join(format!("{name}.cwasm"));
    let sum = dir.join(format!("{name}.blake3"));
    if let (Ok(bytes), Ok(want)) = (std::fs::read(&file), std::fs::read_to_string(&sum)) {
        if blake3::hash(&bytes).to_hex().as_str() == want.trim() {
            if let Some(m) = crate::cwasm::deserialize(&engine, &bytes) {
                return Ok((engine, m));
            }
        }
    }
    progress("Preparing the STEP kernel (first use: about a minute)");
    let module = OcctKernel::compile(&engine).map_err(|e| kerr("kernel", e))?;
    if let Ok(bytes) = module.serialize() {
        let _ = std::fs::create_dir_all(&dir);
        let tmp = dir.join(format!("{name}.tmp{}", std::process::id()));
        if std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &file).is_ok() {
            let _ = std::fs::write(&sum, blake3::hash(&bytes).to_hex().as_str());
        }
        let _ = std::fs::remove_file(&tmp);
    }
    Ok((engine, module))
}

fn kerr(file: &str, e: OcctError) -> StepError {
    StepError::Kernel {
        file: file.to_string(),
        msg: e.to_string(),
    }
}

/// The OpenCascade kernel with one STEP file loaded at a time.
pub struct Occt {
    module: Module,
    limit_mb: u64,
    k: Option<OcctKernel>,
    /// The file loaded, its leaf shapes by part index.
    loaded: Option<(String, Vec<ShapeHandle>)>,
}

impl Occt {
    pub fn new(
        cache: &Path,
        limit_mb: u64,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Occt, StepError> {
        let t = Instant::now();
        let (_, module) = load_module(cache, progress)?;
        profile_say(|| format!("kernel module ready in {:.0} ms", ms(t.elapsed())));
        Ok(Occt {
            module,
            limit_mb,
            k: None,
            loaded: None,
        })
    }

    fn fresh(&mut self) -> Result<&mut OcctKernel, StepError> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(usize::try_from(self.limit_mb << 20).unwrap_or(usize::MAX))
            .build();
        self.loaded = None;
        self.k = Some(
            OcctKernel::from_module_with_limiter(&self.module, limits)
                .map_err(|e| kerr("kernel", e))?,
        );
        self.k.as_mut().ok_or_else(|| StepError::Kernel {
            file: "kernel".into(),
            msg: "no kernel".into(),
        })
    }

    /// Puts the leaf shapes of an earlier import back into a fresh
    /// kernel from their BRep. `None` when anything does not fit: the
    /// caller then reads the STEP text instead.
    fn load_leaves(&mut self, file: &str, blobs: &[Vec<u8>]) -> Option<()> {
        if blobs.is_empty() {
            return None;
        }
        let k = self.fresh().ok()?;
        let mut handles = Vec::with_capacity(blobs.len());
        for b in blobs {
            match k.from_brep_binary(b) {
                Ok(h) => handles.push(h),
                Err(_) => {
                    // A damaged or foreign blob: nothing is kept.
                    self.k = None;
                    self.loaded = None;
                    return None;
                }
            }
        }
        self.loaded = Some((file.to_string(), handles));
        Some(())
    }

    fn err(&mut self, file: &str, e: OcctError) -> StepError {
        // After a trap the kernel's state is undefined: drop it.
        self.k = None;
        self.loaded = None;
        match e {
            OcctError::MemoryLimit { .. } => StepError::MemoryLimit {
                file: file.to_string(),
                limit_mb: self.limit_mb,
            },
            e => kerr(file, e),
        }
    }
}

struct Walk<'a> {
    k: &'a mut OcctKernel,
    doc: DocumentHandle,
    model: Model,
    leaves: Vec<ShapeHandle>,
    params: ImportParams,
    done: usize,
    progress: &'a mut dyn FnMut(&str),
}

fn color(i: &occt_wasm::LabelInfo) -> Option<[f32; 3]> {
    i.has_color.then_some([i.r as f32, i.g as f32, i.b as f32])
}

impl Walk<'_> {
    fn node(
        &mut self,
        label: i32,
        shape: ShapeHandle,
        parent: Option<usize>,
    ) -> Result<(), OcctError> {
        let info = self.k.xcaf_get_label_info(self.doc, label)?;
        let referred = self.k.xcaf_get_referred_label(self.doc, label)?;
        let proto = if referred > 0 {
            self.k.xcaf_get_label_info(self.doc, referred)?
        } else {
            info.clone()
        };
        let loc = self.k.xcaf_get_label_location(self.doc, label)?;
        let mut placement = IDENTITY;
        if loc.len() == 12 {
            placement.copy_from_slice(&loc);
        }
        let name = if info.name.is_empty() || info.name.starts_with("=>") {
            proto.name.clone()
        } else {
            info.name.clone()
        };
        let idx = self.model.nodes.len();
        self.model.nodes.push(Node {
            name,
            color: color(&info).or_else(|| color(&proto)),
            parent,
            children: Vec::new(),
            part: None,
            placement,
        });
        if let Some(p) = parent {
            self.model.nodes[p].children.push(idx);
        }
        let labels = if proto.is_assembly {
            self.k
                .xcaf_get_child_labels(self.doc, if referred > 0 { referred } else { label })?
        } else {
            Vec::new()
        };
        if !labels.is_empty() && self.k.get_shape_type(shape)? == "compound" {
            let shapes = self.k.iter_shapes(shape)?;
            if shapes.len() == labels.len() {
                for (l, s) in labels.into_iter().zip(shapes) {
                    self.node(l, s, Some(idx))?;
                }
                return Ok(());
            }
            self.model.warnings.push(format!(
                "{}: the assembly's components do not match its shape; drawn as one part",
                self.model.nodes[idx].name
            ));
        }
        // A part OpenCascade cannot read (no geometry, a bad face) is
        // left empty with a warning; a trap ends the import.
        let part = match self.part(shape) {
            Ok(p) => p,
            Err(OcctError::Operation { operation, message }) => {
                self.model.warnings.push(format!(
                    "{}: {operation}: {message}",
                    self.model.nodes[idx].name
                ));
                Part {
                    bbox: Box3::EMPTY,
                    ..Default::default()
                }
            }
            Err(e) => return Err(e),
        };
        self.model.nodes[idx].part = Some(self.model.parts.len());
        self.model.bbox.union(&part.bbox);
        self.model.parts.push(part);
        self.leaves.push(shape);
        self.done += 1;
        if self.done.is_multiple_of(25) {
            (self.progress)(&format!("Reading the model: {} parts", self.done));
        }
        Ok(())
    }

    fn part(&mut self, s: ShapeHandle) -> Result<Part, OcctError> {
        let k = &mut *self.k;
        let mut p = Part {
            bbox: Box3::EMPTY,
            ..Default::default()
        };
        let bb = k.get_bounding_box(s, false)?;
        p.bbox.add([bb.min.x, bb.min.y, bb.min.z]);
        p.bbox.add([bb.max.x, bb.max.y, bb.max.z]);
        if p.bbox.is_empty() {
            return Ok(p);
        }
        let d = p.bbox.size();
        let diag = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let defl = (diag * self.params.deflection).max(self.params.min_deflection);
        let mesh = k.tessellate(s, defl, self.params.angular)?;
        p.positions = mesh
            .positions
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        let n = p.positions.len() as u32;
        p.triangles = mesh
            .indices
            .chunks_exact(3)
            .map(|c| [c[0], c[1], c[2]])
            .filter(|t| t.iter().all(|i| *i < n))
            .collect();
        let solid = matches!(k.get_shape_type(s)?.as_str(), "solid" | "compsolid")
            || !k.get_sub_shapes(s, "solid")?.is_empty();
        let edges = k.get_sub_shapes(s, "edge")?;
        let faces_of = k.ancestors_indexed(s, "edge", "face")?;
        let wf = k.wireframe(s, defl, 0)?;
        let mut poly: HashMap<usize, Vec<[f64; 3]>> = HashMap::new();
        for (g, idx) in wf
            .edge_groups
            .chunks_exact(3)
            .zip(wf.edge_groups_indexed.iter())
        {
            // Start and count are in floats (three per point).
            let (start, count) = (g[0].max(0) as usize / 3, g[1].max(0) as usize / 3);
            let pts: Vec<[f64; 3]> = wf
                .points
                .chunks_exact(3)
                .skip(start)
                .take(count)
                .map(|c| [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])])
                .collect();
            poly.insert(*idx as usize, pts);
        }
        for (i, e) in edges.iter().enumerate() {
            let nfaces = faces_of
                .offsets
                .get(i + 1)
                .zip(faces_of.offsets.get(i))
                .map_or(2, |(b, a)| (b - a).max(0));
            // Seams of closed faces (one face on both sides) are not edges
            // of the drawing.
            let seam = solid && nfaces == 1;
            let Some(points) = poly.remove(&i) else {
                continue;
            };
            if seam || points.len() < 2 {
                continue;
            }
            let curve = match k.curve_data(*e) {
                Ok(c) => match c.geometry {
                    CurveGeometry::Line { .. } => Curve::Line {
                        a: points[0],
                        b: points[points.len() - 1],
                    },
                    CurveGeometry::Circle {
                        center,
                        axis,
                        x_direction,
                        radius,
                    } => Curve::Circle {
                        center: [center.x, center.y, center.z],
                        axis: [axis.x, axis.y, axis.z],
                        x_dir: [x_direction.x, x_direction.y, x_direction.z],
                        radius,
                        a0: c.first,
                        a1: c.last,
                    },
                    _ => Curve::Other,
                },
                Err(_) => Curve::Other,
            };
            p.edges.push(Edge { curve, points });
        }
        for v in k.get_sub_shapes(s, "vertex")? {
            let q = k.vertex_position(v)?;
            if q.len() == 3 {
                p.vertices.push([q[0], q[1], q[2]]);
            }
            let _ = k.release(v);
        }
        for e in edges {
            let _ = k.release(e);
        }
        Ok(p)
    }
}

impl ModelKernel for Occt {
    fn import(
        &mut self,
        file: &str,
        data: &[u8],
        params: &ImportParams,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Model, StepError> {
        let text = String::from_utf8_lossy(data);
        let r = (|| -> Result<(Model, Vec<ShapeHandle>), OcctError> {
            let k = self.fresh().map_err(|e| OcctError::Memory(e.to_string()))?;
            progress("Reading the assembly tree");
            let doc = k.xcaf_import_step(&text)?;
            progress("Reading the shapes");
            let shape = k.import_step(&text)?;
            let roots = k.xcaf_get_root_labels(doc)?;
            let mut w = Walk {
                k,
                doc,
                model: Model {
                    bbox: Box3::EMPTY,
                    ..Default::default()
                },
                leaves: Vec::new(),
                params: params.clone(),
                done: 0,
                progress,
            };
            let tops = if roots.len() == 1 {
                vec![shape]
            } else {
                w.k.iter_shapes(shape)?
            };
            if tops.len() == roots.len() && !roots.is_empty() {
                for (l, s) in roots.into_iter().zip(tops) {
                    w.node(l, s, None)?;
                }
            } else {
                // No usable assembly structure: one part.
                w.model
                    .warnings
                    .push("no assembly structure; drawn as one part".into());
                w.model.nodes.push(Node {
                    name: file.to_string(),
                    placement: IDENTITY,
                    part: Some(0),
                    ..Default::default()
                });
                let p = w.part(shape)?;
                w.model.bbox.union(&p.bbox);
                w.model.parts.push(p);
                w.leaves.push(shape);
            }
            let _ = w.k.xcaf_close(doc);
            Ok((w.model, w.leaves))
        })();
        match r {
            Ok((m, leaves)) => {
                self.loaded = Some((file.to_string(), leaves));
                Ok(m)
            }
            Err(e) => Err(self.err(file, e)),
        }
    }

    fn exact_lines(
        &mut self,
        file: &str,
        data: &[u8],
        params: &ImportParams,
        parts: &[usize],
        view: &View,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Vec<Line2>, StepError> {
        if self.loaded.as_ref().map(|(f, _)| f.as_str()) != Some(file) {
            self.import(file, data, params, progress)?;
        }
        let leaves: Vec<ShapeHandle> = match &self.loaded {
            Some((_, l)) => parts.iter().filter_map(|i| l.get(*i).copied()).collect(),
            None => Vec::new(),
        };
        progress("Removing hidden lines (exact)");
        let defl = params.min_deflection.max(0.005);
        let r = (|| -> Result<Vec<Line2>, OcctError> {
            let k = self
                .k
                .as_mut()
                .ok_or_else(|| OcctError::Memory("no kernel".into()))?;
            hlr(k, &leaves, view, defl)
        })();
        r.map_err(|e| self.err(file, e))
    }

    fn leaves_brep(&mut self) -> Option<Vec<Vec<u8>>> {
        let leaves = self.loaded.as_ref().map(|(_, l)| l.clone())?;
        if leaves.is_empty() {
            return None;
        }
        let k = self.k.as_mut()?;
        let mut out = Vec::with_capacity(leaves.len());
        for s in leaves {
            out.push(k.to_brep_binary(s).ok()?);
        }
        Some(out)
    }

    fn section(
        &mut self,
        src: &crate::Shapes<'_>,
        params: &ImportParams,
        req: &SectionRequest,
        view: &View,
        watch: &mut crate::Watch<'_>,
    ) -> Result<SectionResult, StepError> {
        let file = src.file;
        if self.loaded.as_ref().map(|(f, _)| f.as_str()) != Some(file) {
            let t = Instant::now();
            let from_brep = src.leaves.and_then(|b| self.load_leaves(file, b));
            // (`load_leaves` leaves the kernel empty when it fails, so
            // the STEP path below starts from a fresh one.)
            if from_brep.is_some() {
                profile_say(|| format!("shapes read from BRep in {:.0} ms", ms(t.elapsed())));
            } else {
                self.import(file, src.step, params, watch.progress)?;
                profile_say(|| format!("model read into the kernel in {:.0} ms", ms(t.elapsed())));
            }
        }
        let leaves: Vec<(usize, ShapeHandle)> = match &self.loaded {
            Some((_, l)) => req
                .parts
                .iter()
                .filter_map(|i| l.get(*i).map(|h| (*i, *h)))
                .collect(),
            None => Vec::new(),
        };
        watch.say("Cutting the model");
        let defl = params.min_deflection.max(0.005);
        let cancel = watch.cancel;
        let r = (|| -> Result<SectionResult, OcctError> {
            let k = self
                .k
                .as_mut()
                .ok_or_else(|| OcctError::Memory("no kernel".into()))?;
            cut_and_draw(k, &leaves, req, view, defl, cancel)
        })();
        if cancel() {
            return Err(StepError::Cancelled {
                file: file.to_string(),
            });
        }
        r.map_err(|e| self.err(file, e))
    }
}

/// Exact hidden-line removal of `shapes` seen in `view`.
fn hlr(
    k: &mut OcctKernel,
    shapes: &[ShapeHandle],
    view: &View,
    defl: f64,
) -> Result<Vec<Line2>, OcctError> {
    let c = k.make_compound(shapes)?;
    let [u, _, w] = view.basis;
    // OpenCascade's projector: the view direction points towards
    // the viewer, x is the drawing's right.
    let pd = k.project_edges(c, 0.0, 0.0, 0.0, w[0], w[1], w[2], u[0], u[1], u[2], true)?;
    let mut out = Vec::new();
    for (h, visible, outline) in [
        (pd.visible_sharp, true, false),
        (pd.visible_smooth, true, false),
        (pd.visible_outline, true, true),
        (pd.hidden_sharp, false, false),
        (pd.hidden_smooth, false, false),
        (pd.hidden_outline, false, true),
    ] {
        if h.id() == 0 {
            continue;
        }
        let edges = k.get_sub_shapes(h, "edge")?;
        let wf = k.wireframe(h, defl, 0)?;
        let mut poly: HashMap<usize, Vec<[f64; 2]>> = HashMap::new();
        for (g, idx) in wf
            .edge_groups
            .chunks_exact(3)
            .zip(wf.edge_groups_indexed.iter())
        {
            let pts = wf
                .points
                .chunks_exact(3)
                .skip(g[0].max(0) as usize / 3)
                .take(g[1].max(0) as usize / 3)
                .map(|c| [f64::from(c[0]), f64::from(c[1])])
                .collect();
            poly.insert(*idx as usize, pts);
        }
        for (i, e) in edges.iter().enumerate() {
            let Some(points) = poly.remove(&i) else {
                continue;
            };
            if points.len() < 2 {
                continue;
            }
            let seg = match k.curve_data(*e).map(|c| (c.first, c.last, c.geometry)) {
                Ok((
                    a0,
                    a1,
                    CurveGeometry::Circle {
                        center,
                        radius,
                        x_direction,
                        axis,
                    },
                )) => {
                    // In the projection plane; turn the angles into
                    // the plane's x/y frame.
                    let base = x_direction.y.atan2(x_direction.x);
                    let s = if axis.z < 0.0 { -1.0 } else { 1.0 };
                    Seg2::Arc {
                        c: [center.x, center.y],
                        r: radius,
                        a0: base + s * a0,
                        a1: base + s * a1,
                    }
                }
                _ => Seg2::Poly(points),
            };
            out.push(Line2 {
                seg,
                visible,
                silhouette: outline,
                node: None,
            });
        }
        let _ = k.release(h);
    }
    let _ = k.release(c);
    Ok(out)
}

/// The half of space on the far side of the plane (where the normal
/// points). occt-wasm's `half_space(point, normal)` keeps the side the
/// normal points to; checked on a box below in the tests.
pub(crate) fn half_space(
    k: &mut OcctKernel,
    plane: &SectionPlane,
) -> Result<ShapeHandle, OcctError> {
    let (o, n) = (plane.origin, plane.normal);
    k.half_space(o[0], o[1], o[2], n[0], n[1], n[2])
}

/// Where a part lies relative to the plane, by its bounding box.
fn side_of(k: &mut OcctKernel, s: ShapeHandle, plane: &SectionPlane) -> Result<i8, OcctError> {
    let b = k.get_bounding_box(s, false)?;
    let tol = 1e-6;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for x in [b.min.x, b.max.x] {
        for y in [b.min.y, b.max.y] {
            for z in [b.min.z, b.max.z] {
                let d = dot(sub([x, y, z], plane.origin), plane.normal);
                lo = lo.min(d);
                hi = hi.max(d);
            }
        }
    }
    Ok(if hi < -tol {
        -1
    } else if lo > tol {
        1
    } else {
        0
    })
}

/// Milliseconds of a duration.
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Prints a profiling line when `KDRAFT_SECTION_PROFILE` is set.
fn profile_say(line: impl Fn() -> String) {
    if std::env::var_os("KDRAFT_SECTION_PROFILE").is_some() {
        eprintln!("section profile: {}", line());
    }
}

/// Where the time of a cut went, printed when `KDRAFT_SECTION_PROFILE`
/// is set (any value). Timing a phase costs one `Instant::now()` per
/// kernel call, which is nothing beside the call itself, so it is
/// always collected and only the printing is behind the variable.
#[derive(Default)]
struct CutProfile {
    parts: usize,
    /// Parts the plane goes through (the ones that need a boolean).
    across: usize,
    side_of: Duration,
    half_space: Duration,
    common: Duration,
    is_valid: Duration,
    cut_loops: Duration,
    hlr: Duration,
}

impl CutProfile {
    fn report(&self, whole: Duration) {
        if std::env::var_os("KDRAFT_SECTION_PROFILE").is_none() {
            return;
        }
        let pc = |d: Duration| {
            if whole.is_zero() {
                0.0
            } else {
                d.as_secs_f64() / whole.as_secs_f64() * 100.0
            }
        };
        eprintln!(
            "section profile: {} parts, {} across the plane, {:.1} ms in all",
            self.parts,
            self.across,
            ms(whole)
        );
        for (what, d) in [
            ("side_of", self.side_of),
            ("half_space", self.half_space),
            ("common", self.common),
            ("is_valid", self.is_valid),
            ("cut_loops", self.cut_loops),
            ("hlr", self.hlr),
        ] {
            eprintln!("  {what:11} {:9.1} ms  {:5.1} %", ms(d), pc(d));
        }
    }
}

/// The cut: parts behind the plane (seen along its normal) whole, parts
/// in front of it left out, parts across it cut (unless excluded, then
/// whole); the cut faces as closed outlines in the view's drawing plane;
/// the visible and hidden lines of what remains.
fn cut_and_draw(
    k: &mut OcctKernel,
    leaves: &[(usize, ShapeHandle)],
    req: &SectionRequest,
    view: &View,
    defl: f64,
    // Asked between parts and before the hidden-line pass: a cut that
    // nothing wants any more stops there. A single kernel call cannot be
    // interrupted (see `docs/STEP.md`), so the wait is at most one part
    // or one hidden-line pass.
    cancel: &dyn Fn() -> bool,
) -> Result<SectionResult, OcctError> {
    let plane = &req.plane;
    let n = crate::model::norm(plane.normal);
    let plane = SectionPlane {
        origin: plane.origin,
        normal: n,
    };
    let mut out = SectionResult::default();
    let mut keep: Vec<ShapeHandle> = Vec::new();
    // The kept half: material on the far side of the plane.
    let mut half: Option<ShapeHandle> = None;
    let whole = Instant::now();
    let mut prof = CutProfile {
        parts: leaves.len(),
        ..Default::default()
    };
    for &(i, s) in leaves {
        if cancel() {
            return Ok(SectionResult::default());
        }
        let t = Instant::now();
        let side = side_of(k, s, &plane);
        prof.side_of += t.elapsed();
        match side {
            Ok(-1) => continue,
            Ok(1) => {
                keep.push(s);
                continue;
            }
            Ok(_) => {}
            Err(OcctError::Operation { .. }) => continue,
            Err(e) => return Err(e),
        }
        if req.excluded.contains(&i) {
            keep.push(s);
            continue;
        }
        prof.across += 1;
        if half.is_none() {
            let t = Instant::now();
            half = Some(half_space(k, &plane)?);
            prof.half_space += t.elapsed();
        }
        let hs = half.unwrap_or(s);
        let cut = if req.fail.contains(&i) {
            Err(OcctError::Operation {
                operation: "common".into(),
                message: "simulated failure".into(),
            })
        } else {
            let t = Instant::now();
            let r = k.common(s, hs);
            prof.common += t.elapsed();
            r
        };
        let valid = |k: &mut OcctKernel, c, prof: &mut CutProfile| {
            let t = Instant::now();
            let v = k.is_valid(c).unwrap_or(false);
            prof.is_valid += t.elapsed();
            v
        };
        let cut = match cut {
            Ok(c) if valid(k, c, &mut prof) => Ok(c),
            Ok(_) => Err("the cut is not a valid solid".to_string()),
            Err(OcctError::Operation { operation, message }) => {
                Err(format!("{operation}: {message}"))
            }
            Err(e) => return Err(e),
        };
        match cut {
            Ok(c) => {
                keep.push(c);
                let t = Instant::now();
                let loops = cut_loops(k, c, &plane, view, defl)?;
                prof.cut_loops += t.elapsed();
                if !loops.is_empty() {
                    out.faces.push(CutFace { part: i, loops });
                }
            }
            Err(why) => {
                out.failed.push(i);
                out.warnings
                    .push(format!("part {i}: the cut failed ({why}); drawn uncut"));
                keep.push(s);
            }
        }
    }
    if cancel() {
        return Ok(SectionResult::default());
    }
    let t = Instant::now();
    out.lines = hlr(k, &keep, view, defl)?;
    prof.hlr = t.elapsed();
    prof.report(whole.elapsed());
    Ok(out)
}

/// Closed outlines of the faces of `cut` that lie in the plane, in the
/// view's drawing plane.
fn cut_loops(
    k: &mut OcctKernel,
    cut: ShapeHandle,
    plane: &SectionPlane,
    view: &View,
    defl: f64,
) -> Result<Vec<Vec<[f64; 2]>>, OcctError> {
    let mut loops = Vec::new();
    let tol = 1e-5;
    for f in k.get_sub_shapes(cut, "face")? {
        let b = k.get_bounding_box(f, false)?;
        let mut on = true;
        for x in [b.min.x, b.max.x] {
            for y in [b.min.y, b.max.y] {
                for z in [b.min.z, b.max.z] {
                    if dot(sub([x, y, z], plane.origin), plane.normal).abs() > tol {
                        on = false;
                    }
                }
            }
        }
        if !on {
            continue;
        }
        for w in k.get_sub_shapes(f, "wire")? {
            let wf = k.wireframe(w, defl, 0)?;
            let mut pieces: Vec<Vec<[f64; 2]>> = Vec::new();
            for g in wf.edge_groups.chunks_exact(3) {
                let pts: Vec<[f64; 2]> = wf
                    .points
                    .chunks_exact(3)
                    .skip(g[0].max(0) as usize / 3)
                    .take(g[1].max(0) as usize / 3)
                    .map(|c| {
                        view.project([f64::from(c[0]), f64::from(c[1]), f64::from(c[2])])
                            .0
                    })
                    .collect();
                if pts.len() >= 2 {
                    pieces.push(pts);
                }
            }
            let l = crate::project::join_loop(pieces);
            if l.len() >= 3 {
                loops.push(l);
            }
            let _ = k.release(w);
        }
    }
    Ok(loops)
}

/// Where the cache of a STEP-capable build lives (kept for callers that
/// only have the kernel crate).
pub fn module_file(cache: &Path) -> Result<PathBuf, StepError> {
    let engine = Engine::new(&OcctKernel::engine_config()).map_err(|e| StepError::Kernel {
        file: "kernel".into(),
        msg: e.to_string(),
    })?;
    Ok(cache
        .join("step")
        .join(format!("{}.cwasm", module_name(&engine))))
}

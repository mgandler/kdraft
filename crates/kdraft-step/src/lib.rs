//! STEP models for kdraft: import through a [`ModelKernel`] (OpenCascade
//! compiled to WebAssembly, feature `kernel`), the model's assembly tree,
//! meshes and edges ([`model`]), views and hidden-line removal
//! ([`project`]), and a disk cache keyed by the file's hash.
//!
//! Imports run in a child process (the program itself started with
//! [`WORKER_ARG`]) so that a time limit can stop them, a kernel failure
//! cannot take the editor down and the kernel's memory is returned when
//! it ends; see docs/STEP.md.
#![deny(unsafe_code)]

pub mod codec;
mod error;
pub mod model;
pub mod project;

#[cfg(feature = "kernel")]
mod cwasm;
#[cfg(feature = "kernel")]
pub mod kernel;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub use error::StepError;
pub use model::Model;
use project::{
    CutFace, Line2, Method, Orientation, SectionPlane, SectionRequest, SectionResult, Seg2, View,
};

/// First argument that turns kdraft's programs into the STEP worker.
pub const WORKER_ARG: &str = "--kdraft-step-worker";

/// Whether this build can read STEP files.
pub const fn available() -> bool {
    cfg!(feature = "kernel")
}

/// How finely the kernel tessellates.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportParams {
    /// Linear deflection as a fraction of each part's diagonal.
    pub deflection: f64,
    /// Smallest linear deflection, mm.
    pub min_deflection: f64,
    /// Angular deflection, radians.
    pub angular: f64,
}

impl Default for ImportParams {
    fn default() -> Self {
        ImportParams {
            deflection: 1e-3,
            min_deflection: 0.005,
            angular: 0.35,
        }
    }
}

impl ImportParams {
    fn key(&self) -> String {
        format!(
            "{}-{}-{}",
            self.deflection, self.min_deflection, self.angular
        )
    }
}

/// What a model kernel does for kdraft. OpenCascade (WebAssembly) is the
/// one implementation; a native build could replace it.
pub trait ModelKernel {
    /// Reads a STEP file (`file` names it in messages).
    fn import(
        &mut self,
        file: &str,
        data: &[u8],
        params: &ImportParams,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Model, StepError>;

    /// Exact hidden-line removal of the parts `parts` (indices into the
    /// imported model's parts), in drawing coordinates of `view`.
    fn exact_lines(
        &mut self,
        file: &str,
        data: &[u8],
        params: &ImportParams,
        parts: &[usize],
        view: &View,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Vec<Line2>, StepError>;

    /// A section: the shown parts cut at a plane, seen in `view` (which
    /// looks along the plane's normal); lines by exact removal, the cut
    /// faces as outlines.
    fn section(
        &mut self,
        file: &str,
        data: &[u8],
        params: &ImportParams,
        req: &SectionRequest,
        view: &View,
        watch: &mut Watch<'_>,
    ) -> Result<SectionResult, StepError>;
}

/// A section result, encoded for the cache: its lines as
/// [`encode_lines`], then warnings, failed parts and cut faces.
pub fn encode_section(r: &SectionResult) -> Vec<u8> {
    let mut o = b"KDSTEPS\x01".to_vec();
    let lines = encode_lines(&r.lines, Method::Exact);
    o.extend_from_slice(&(lines.len() as u64).to_le_bytes());
    o.extend_from_slice(&lines);
    let u = |o: &mut Vec<u8>, v: usize| o.extend_from_slice(&(v as u32).to_le_bytes());
    u(&mut o, r.warnings.len());
    for w in &r.warnings {
        u(&mut o, w.len());
        o.extend_from_slice(w.as_bytes());
    }
    u(&mut o, r.failed.len());
    for f in &r.failed {
        u(&mut o, *f);
    }
    u(&mut o, r.faces.len());
    for f in &r.faces {
        u(&mut o, f.part);
        u(&mut o, f.loops.len());
        for l in &f.loops {
            u(&mut o, l.len());
            for p in l {
                o.extend_from_slice(&p[0].to_le_bytes());
                o.extend_from_slice(&p[1].to_le_bytes());
            }
        }
    }
    o
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, rest) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = rest;
        Some(a)
    }
    fn u(&mut self) -> Option<usize> {
        let s = self.take(4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
    }
    fn f(&mut self) -> Option<f64> {
        let mut a = [0u8; 8];
        a.copy_from_slice(self.take(8)?);
        Some(f64::from_le_bytes(a))
    }
}

pub fn decode_section(b: &[u8]) -> Option<SectionResult> {
    let mut r = Rd(b.strip_prefix(b"KDSTEPS\x01".as_slice())?);
    let mut n8 = [0u8; 8];
    n8.copy_from_slice(r.take(8)?);
    let ln = usize::try_from(u64::from_le_bytes(n8)).ok()?;
    let (lines, _) = decode_lines(r.take(ln)?)?;
    let mut out = SectionResult {
        lines,
        ..Default::default()
    };
    // Counts are bounded by what is left: `take` fails past the end.
    for _ in 0..r.u()? {
        let k = r.u()?;
        out.warnings
            .push(String::from_utf8_lossy(r.take(k)?).into_owned());
    }
    for _ in 0..r.u()? {
        out.failed.push(r.u()?);
    }
    for _ in 0..r.u()? {
        let part = r.u()?;
        let mut loops = Vec::new();
        for _ in 0..r.u()? {
            let np = r.u()?;
            if np.checked_mul(16)? > r.0.len() {
                return None;
            }
            let mut l = Vec::with_capacity(np);
            for _ in 0..np {
                l.push([r.f()?, r.f()?]);
            }
            loops.push(l);
        }
        out.faces.push(CutFace { part, loops });
    }
    Some(out)
}

/// Where imports and exact views run.
#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    /// In this process (the command line, tests): no hard time limit.
    InProcess,
    /// A child process: this executable (or another kdraft program) with
    /// [`WORKER_ARG`].
    Child(PathBuf),
}

/// STEP access with its cache and limits.
#[derive(Debug, Clone)]
pub struct Step {
    pub cache: PathBuf,
    pub backend: Backend,
    /// Set by the caller to stop a long run: the cut stops at the next
    /// part or before the hidden-line pass, and a child worker is
    /// killed. `None`: nothing cancels.
    pub cancel: Option<Cancel>,
    /// Kernel memory limit, MB (WebAssembly allows up to 4096).
    pub memory_mb: u64,
    /// Time limit of one import or exact view (child process only).
    pub timeout: Duration,
    pub params: ImportParams,
}

/// How a long kernel run talks to its caller: progress notes out, the
/// cancel flag in. One argument rather than two, because they always
/// travel together and a kernel call already takes plenty.
pub struct Watch<'a> {
    pub progress: &'a mut dyn FnMut(&str),
    pub cancel: &'a dyn Fn() -> bool,
}

impl Watch<'_> {
    pub fn say(&mut self, what: &str) {
        (self.progress)(what);
    }

    pub fn cancelled(&self) -> bool {
        (self.cancel)()
    }
}

/// A flag a caller sets to stop a long kernel run: the work stops at
/// the next step it can and the call returns [`StepError::Cancelled`].
/// A single kernel call cannot be interrupted from outside (the wasm
/// engine is built without epoch interruption and its store is not
/// reachable), so the wait is one part of a cut or one hidden-line
/// pass; see `docs/STEP.md`.
pub type Cancel = std::sync::Arc<std::sync::atomic::AtomicBool>;

/// The blake3 hash of a file, hex.
pub fn file_hash(path: &Path) -> Result<String, StepError> {
    let b = std::fs::read(path).map_err(|e| StepError::io("reading", path, e))?;
    Ok(blake3::hash(&b).to_hex().to_string())
}

fn display(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |f| f.to_string_lossy().into_owned(),
    )
}

/// Lines of a view, encoded for the cache.
pub fn encode_lines(lines: &[Line2], method: Method) -> Vec<u8> {
    let mut o = b"KDSTEPL\x01".to_vec();
    o.push(u8::from(method == Method::Exact));
    let f = |o: &mut Vec<u8>, v: f64| o.extend_from_slice(&v.to_le_bytes());
    o.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    for l in lines {
        o.push(u8::from(l.visible) | (u8::from(l.silhouette) << 1));
        o.extend_from_slice(&l.node.map_or(u32::MAX, |n| n as u32).to_le_bytes());
        match &l.seg {
            Seg2::Poly(p) => {
                o.push(0);
                o.extend_from_slice(&(p.len() as u32).to_le_bytes());
                for q in p {
                    f(&mut o, q[0]);
                    f(&mut o, q[1]);
                }
            }
            Seg2::Arc { c, r, a0, a1 } => {
                o.push(1);
                for v in [c[0], c[1], *r, *a0, *a1] {
                    f(&mut o, v);
                }
            }
        }
    }
    o
}

pub fn decode_lines(b: &[u8]) -> Option<(Vec<Line2>, Method)> {
    let mut r = b.strip_prefix(b"KDSTEPL\x01".as_slice())?;
    let mut take = |n: usize| -> Option<&[u8]> {
        let (a, rest) = (r.get(..n)?, r.get(n..)?);
        r = rest;
        Some(a)
    };
    let method = if take(1)?[0] == 1 {
        Method::Exact
    } else {
        Method::Mesh
    };
    let u32_ = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    let n = u32_(take(4)?) as usize;
    let mut out = Vec::with_capacity(n.min(1 << 20));
    for _ in 0..n {
        let flags = take(1)?[0];
        let node = u32_(take(4)?);
        let seg = match take(1)?[0] {
            0 => {
                let k = u32_(take(4)?) as usize;
                let raw = take(k.checked_mul(16)?)?;
                Seg2::Poly(
                    raw.chunks_exact(16)
                        .map(|c| {
                            let mut a = [0u8; 8];
                            let mut b2 = [0u8; 8];
                            a.copy_from_slice(&c[..8]);
                            b2.copy_from_slice(&c[8..]);
                            [f64::from_le_bytes(a), f64::from_le_bytes(b2)]
                        })
                        .collect(),
                )
            }
            _ => {
                let raw = take(40)?;
                let v: Vec<f64> = raw
                    .chunks_exact(8)
                    .map(|c| {
                        let mut a = [0u8; 8];
                        a.copy_from_slice(c);
                        f64::from_le_bytes(a)
                    })
                    .collect();
                Seg2::Arc {
                    c: [v[0], v[1]],
                    r: v[2],
                    a0: v[3],
                    a1: v[4],
                }
            }
        };
        out.push(Line2 {
            seg,
            visible: flags & 1 != 0,
            silhouette: flags & 2 != 0,
            node: (node != u32::MAX).then_some(node as usize),
        });
    }
    Some((out, method))
}

/// A view request: which leaf nodes, which orientation, which removal.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewRequest {
    pub nodes: Vec<usize>,
    pub orientation: Orientation,
    /// `None`: chosen by size ([`project::auto_method`]).
    pub method: Option<Method>,
}

impl ViewRequest {
    fn key(&self, model_key: &str) -> String {
        let o = match self.orientation {
            Orientation::Free { azimuth, elevation } => format!("free{azimuth}/{elevation}"),
            o => o.name().to_string(),
        };
        let mut h = blake3::Hasher::new();
        h.update(model_key.as_bytes());
        h.update(o.as_bytes());
        h.update(format!("{:?}{:?}", self.nodes, self.method.map(Method::name)).as_bytes());
        h.finalize().to_hex()[..32].to_string()
    }
}

impl Step {
    pub fn new(cache: PathBuf, backend: Backend) -> Step {
        Step {
            cache,
            backend,
            cancel: None,
            memory_mb: 3072,
            timeout: Duration::from_secs(600),
            params: ImportParams::default(),
        }
    }

    /// The same access with a cancel flag (one job's).
    #[must_use]
    pub fn with_cancel(mut self, c: Option<Cancel>) -> Step {
        self.cancel = c;
        self
    }

    /// Whether the caller has asked for the work to stop.
    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn model_key(&self, hash: &str) -> String {
        format!(
            "{hash}-{}",
            blake3::hash(self.params.key().as_bytes())
                .to_hex()
                .as_str()
                .get(..8)
                .unwrap_or("")
        )
    }

    fn model_file(&self, key: &str) -> PathBuf {
        self.cache
            .join("step")
            .join("models")
            .join(format!("{key}.model"))
    }

    /// The model of a STEP file: from the cache, else imported.
    pub fn import(
        &self,
        path: &Path,
        progress: &mut dyn FnMut(&str),
    ) -> Result<(Model, String), StepError> {
        let hash = file_hash(path)?;
        let key = self.model_key(&hash);
        let file = self.model_file(&key);
        if let Ok(b) = std::fs::read(&file) {
            if let Ok(m) = codec::decode(&b) {
                return Ok((m, key));
            }
        }
        if !available() {
            return Err(StepError::NoKernel {
                file: display(path),
            });
        }
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&self.cache));
        match &self.backend {
            Backend::InProcess => {
                let m = in_process::import(self, path, progress)?;
                write_atomic(&file, &codec::encode(&m));
                Ok((m, key))
            }
            Backend::Child(exe) => {
                self.child(
                    exe,
                    path,
                    &["import".into(), file.display().to_string()],
                    progress,
                )?;
                let b = std::fs::read(&file).map_err(|e| StepError::io("reading", &file, e))?;
                let m = codec::decode(&b).map_err(|source| StepError::Codec {
                    file: display(path),
                    source,
                })?;
                Ok((m, key))
            }
        }
    }

    /// The lines of a view: from the cache, else computed (mesh removal
    /// here, exact removal through the kernel).
    pub fn lines(
        &self,
        path: &Path,
        model: &Model,
        model_key: &str,
        req: &ViewRequest,
        progress: &mut dyn FnMut(&str),
    ) -> Result<(Vec<Line2>, Method), StepError> {
        let file = self
            .cache
            .join("step")
            .join("views")
            .join(format!("{}.lines", req.key(model_key)));
        if let Some(r) = std::fs::read(&file).ok().and_then(|b| decode_lines(&b)) {
            return Ok(r);
        }
        let parts: Vec<usize> = req
            .nodes
            .iter()
            .filter_map(|n| model.nodes.get(*n)?.part)
            .collect();
        let method = req
            .method
            .unwrap_or_else(|| project::auto_method(model, &parts));
        let view = View::of(req.orientation);
        let lines = match method {
            Method::Mesh => project::mesh_lines(model, &req.nodes, &view),
            Method::Exact if !available() => {
                return Err(StepError::NoKernel {
                    file: display(path),
                });
            }
            Method::Exact => match &self.backend {
                Backend::InProcess => in_process::exact(self, path, &parts, &view, progress)?,
                Backend::Child(exe) => {
                    let o = match req.orientation {
                        Orientation::Free { azimuth, elevation } => {
                            format!("free:{azimuth}:{elevation}")
                        }
                        o => o.name().to_string(),
                    };
                    let csv = parts
                        .iter()
                        .map(|p| p.to_string())
                        .collect::<Vec<_>>()
                        .join(",");
                    self.child(
                        exe,
                        path,
                        &["exact".into(), file.display().to_string(), o, csv],
                        progress,
                    )?;
                    let b = std::fs::read(&file).map_err(|e| StepError::io("reading", &file, e))?;
                    return decode_lines(&b).ok_or_else(|| StepError::Worker {
                        file: display(path),
                        msg: "damaged view file".into(),
                    });
                }
            },
        };
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&self.cache));
        write_atomic(&file, &encode_lines(&lines, method));
        Ok((lines, method))
    }

    /// A section view (exact removal only): from the cache, else cut and
    /// drawn by the kernel. `up` is the view's up direction (in the
    /// plane).
    pub fn section(
        &self,
        path: &Path,
        model_key: &str,
        req: &SectionRequest,
        up: model::V3,
        progress: &mut dyn FnMut(&str),
    ) -> Result<SectionResult, StepError> {
        let p = req.plane;
        let mut h = blake3::Hasher::new();
        h.update(model_key.as_bytes());
        h.update(
            format!(
                "{:?}{:?}{:?}{:?}{:?}{:?}",
                p.origin, p.normal, up, req.parts, req.excluded, req.fail
            )
            .as_bytes(),
        );
        let file = self
            .cache
            .join("step")
            .join("views")
            .join(format!("{}.section", &h.finalize().to_hex()[..32]));
        if let Some(r) = std::fs::read(&file).ok().and_then(|b| decode_section(&b)) {
            return Ok(r);
        }
        if !available() {
            return Err(StepError::NoKernel {
                file: display(path),
            });
        }
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&self.cache));
        let view = project::section_view(&p, up);
        match &self.backend {
            Backend::InProcess => {
                let r = in_process::section(self, path, req, &view, progress)?;
                if self.cancelled() {
                    return Err(StepError::Cancelled {
                        file: display(path),
                    });
                }
                write_atomic(&file, &encode_section(&r));
                Ok(r)
            }
            Backend::Child(exe) => {
                let mut plane = p.origin.to_vec();
                plane.extend(p.normal);
                self.child(
                    exe,
                    path,
                    &[
                        "section".into(),
                        file.display().to_string(),
                        csv_f(&plane),
                        csv_f(&up),
                        csv_u(&req.parts),
                        csv_u(&req.excluded),
                        csv_u(&req.fail),
                    ],
                    progress,
                )?;
                let b = std::fs::read(&file).map_err(|e| StepError::io("reading", &file, e))?;
                decode_section(&b).ok_or_else(|| StepError::Worker {
                    file: display(path),
                    msg: "damaged section file".into(),
                })
            }
        }
    }

    /// Runs the worker and waits, at most [`Step::timeout`].
    fn child(
        &self,
        exe: &Path,
        path: &Path,
        args: &[String],
        progress: &mut dyn FnMut(&str),
    ) -> Result<(), StepError> {
        let name = display(path);
        let mut cmd = Command::new(exe);
        cmd.arg(WORKER_ARG)
            .args(args.iter().take(2))
            .arg(path)
            .arg(&self.cache)
            .arg(self.memory_mb.to_string())
            .args(args.iter().skip(2))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| StepError::Worker {
            file: name.clone(),
            msg: format!("cannot start {}: {e}", exe.display()),
        })?;
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let out = child.stdout.take();
        let err = child.stderr.take();
        let t1 = std::thread::spawn({
            let tx = tx.clone();
            move || {
                if let Some(o) = out {
                    for l in BufReader::new(o).lines().map_while(Result::ok) {
                        let _ = tx.send(l);
                    }
                }
            }
        });
        let t2 = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = err {
                for l in BufReader::new(e).lines().map_while(Result::ok) {
                    s.push_str(&l);
                    s.push('\n');
                }
            }
            s
        });
        let start = Instant::now();
        let status = loop {
            while let Ok(l) = rx.try_recv() {
                if let Some(p) = l.strip_prefix("progress: ") {
                    progress(p);
                }
            }
            if self.cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(StepError::Cancelled { file: name });
            }
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(StepError::Timeout {
                        file: name,
                        secs: self.timeout.as_secs(),
                    });
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(30)),
                Err(e) => {
                    return Err(StepError::Worker {
                        file: name,
                        msg: e.to_string(),
                    })
                }
            }
        };
        let _ = t1.join();
        let stderr = t2.join().unwrap_or_default();
        while let Ok(l) = rx.try_recv() {
            if let Some(p) = l.strip_prefix("progress: ") {
                progress(p);
            }
        }
        if status.success() {
            return Ok(());
        }
        let msg = stderr
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("error: "))
            .map(str::to_string);
        if let Some(m) = msg.as_deref().and_then(|m| m.strip_prefix("memory ")) {
            return Err(StepError::MemoryLimit {
                file: name,
                limit_mb: m.trim().parse().unwrap_or(self.memory_mb),
            });
        }
        Err(StepError::Worker {
            file: name,
            msg: msg.unwrap_or_else(|| format!("ended with {status}")),
        })
    }
}

fn csv_f(v: &[f64]) -> String {
    v.iter()
        .map(|x| format!("{x:?}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn csv_u(v: &[usize]) -> String {
    v.iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_f(s: &str) -> Vec<f64> {
    s.split(',').filter_map(|x| x.parse().ok()).collect()
}

fn parse_u(s: &str) -> Vec<usize> {
    s.split(',').filter_map(|x| x.parse().ok()).collect()
}

fn write_atomic(file: &Path, bytes: &[u8]) {
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(feature = "kernel")]
mod in_process {
    use super::*;

    pub fn import(
        s: &Step,
        path: &Path,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Model, StepError> {
        let data = std::fs::read(path).map_err(|e| StepError::io("reading", path, e))?;
        let mut k = kernel::Occt::new(&s.cache, s.memory_mb, progress)?;
        k.import(&display(path), &data, &s.params, progress)
    }

    pub fn exact(
        s: &Step,
        path: &Path,
        parts: &[usize],
        view: &View,
        progress: &mut dyn FnMut(&str),
    ) -> Result<Vec<Line2>, StepError> {
        let data = std::fs::read(path).map_err(|e| StepError::io("reading", path, e))?;
        let mut k = kernel::Occt::new(&s.cache, s.memory_mb, progress)?;
        k.exact_lines(&display(path), &data, &s.params, parts, view, progress)
    }

    pub fn section(
        s: &Step,
        path: &Path,
        req: &SectionRequest,
        view: &View,
        progress: &mut dyn FnMut(&str),
    ) -> Result<SectionResult, StepError> {
        let data = std::fs::read(path).map_err(|e| StepError::io("reading", path, e))?;
        let mut k = kernel::Occt::new(&s.cache, s.memory_mb, progress)?;
        let cancel = s.cancel.clone();
        let stop = move || {
            cancel
                .as_ref()
                .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
        };
        let mut watch = Watch {
            progress,
            cancel: &stop,
        };
        k.section(&display(path), &data, &s.params, req, view, &mut watch)
    }
}

#[cfg(not(feature = "kernel"))]
mod in_process {
    use super::*;

    pub fn import(_: &Step, path: &Path, _: &mut dyn FnMut(&str)) -> Result<Model, StepError> {
        Err(StepError::NoKernel {
            file: display(path),
        })
    }

    pub fn exact(
        _: &Step,
        path: &Path,
        _: &[usize],
        _: &View,
        _: &mut dyn FnMut(&str),
    ) -> Result<Vec<Line2>, StepError> {
        Err(StepError::NoKernel {
            file: display(path),
        })
    }

    pub fn section(
        _: &Step,
        path: &Path,
        _: &SectionRequest,
        _: &View,
        _: &mut dyn FnMut(&str),
    ) -> Result<SectionResult, StepError> {
        Err(StepError::NoKernel {
            file: display(path),
        })
    }
}

/// The worker's entry: call first thing in `main` with the program's
/// arguments; returns the exit code when this process is a worker.
///
/// `--kdraft-step-worker import <out.model> <file.step> <cache> <memory MB>`
/// `--kdraft-step-worker exact <out.lines> <file.step> <cache> <memory MB> <orientation> <parts>`
pub fn worker_main(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some(WORKER_ARG) {
        return None;
    }
    let mut progress = |p: &str| println!("progress: {p}");
    let r = (|| -> Result<(), StepError> {
        let a = |i: usize| args.get(i).cloned().unwrap_or_default();
        let (job, out, file, cache) = (
            a(2),
            PathBuf::from(a(3)),
            PathBuf::from(a(4)),
            PathBuf::from(a(5)),
        );
        let mut s = Step::new(cache, Backend::InProcess);
        s.memory_mb = a(6).parse().unwrap_or(3072);
        match job.as_str() {
            "import" => {
                let m = in_process::import(&s, &file, &mut progress)?;
                write_atomic(&out, &codec::encode(&m));
            }
            "exact" => {
                let o = a(7);
                let orientation = match o.strip_prefix("free:").and_then(|x| x.split_once(':')) {
                    Some((az, el)) => Orientation::Free {
                        azimuth: az.parse().unwrap_or(0.0),
                        elevation: el.parse().unwrap_or(0.0),
                    },
                    None => Orientation::parse(&o).unwrap_or(Orientation::Front),
                };
                let parts: Vec<usize> = a(8).split(',').filter_map(|x| x.parse().ok()).collect();
                let lines =
                    in_process::exact(&s, &file, &parts, &View::of(orientation), &mut progress)?;
                write_atomic(&out, &encode_lines(&lines, Method::Exact));
            }
            "section" => {
                let p = parse_f(&a(7));
                let up = parse_f(&a(8));
                if p.len() != 6 || up.len() != 3 {
                    return Err(StepError::Worker {
                        file: display(&file),
                        msg: "bad section arguments".into(),
                    });
                }
                let req = SectionRequest {
                    plane: SectionPlane {
                        origin: [p[0], p[1], p[2]],
                        normal: [p[3], p[4], p[5]],
                    },
                    parts: parse_u(&a(9)),
                    excluded: parse_u(&a(10)),
                    fail: parse_u(&a(11)),
                };
                let view = project::section_view(&req.plane, [up[0], up[1], up[2]]);
                let r = in_process::section(&s, &file, &req, &view, &mut progress)?;
                write_atomic(&out, &encode_section(&r));
            }
            j => {
                return Err(StepError::Worker {
                    file: display(&file),
                    msg: format!("unknown job {j}"),
                })
            }
        }
        Ok(())
    })();
    Some(match r {
        Ok(()) => 0,
        Err(StepError::MemoryLimit { limit_mb, .. }) => {
            eprintln!("error: memory {limit_mb}");
            3
        }
        Err(e) => {
            eprintln!("error: {e}");
            2
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_round_trip() {
        let r = SectionResult {
            lines: vec![Line2 {
                seg: Seg2::Poly(vec![[0.0, 1.0], [2.0, 3.0]]),
                visible: true,
                silhouette: false,
                node: None,
            }],
            faces: vec![CutFace {
                part: 3,
                loops: vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]], vec![]],
            }],
            warnings: vec!["w ä".into()],
            failed: vec![2],
        };
        let b = encode_section(&r);
        assert_eq!(decode_section(&b), Some(r));
        for n in 0..b.len() {
            assert!(decode_section(&b[..n]).is_none(), "{n}");
        }
    }

    #[test]
    fn lines_round_trip() {
        let l = vec![
            Line2 {
                seg: Seg2::Poly(vec![[0.0, 1.0], [2.0, 3.0]]),
                visible: true,
                silhouette: false,
                node: Some(3),
            },
            Line2 {
                seg: Seg2::Arc {
                    c: [1.0, 2.0],
                    r: 3.0,
                    a0: 0.0,
                    a1: 1.0,
                },
                visible: false,
                silhouette: true,
                node: None,
            },
        ];
        let b = encode_lines(&l, Method::Exact);
        assert_eq!(decode_lines(&b), Some((l, Method::Exact)));
        for n in 0..b.len() {
            assert!(decode_lines(&b[..n]).is_none());
        }
    }

    /// Built without the kernel: a STEP file is refused with a plain
    /// reason that names the file.
    #[cfg(not(feature = "kernel"))]
    #[test]
    fn without_the_kernel_the_file_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("part.step");
        std::fs::write(&f, "ISO-10303-21;").unwrap();
        let s = Step::new(t.path().to_path_buf(), Backend::InProcess);
        let e = s.import(&f, &mut |_| {}).unwrap_err();
        assert!(matches!(e, StepError::NoKernel { .. }));
        let m = e.to_string();
        assert!(
            m.contains("part.step") && m.contains("no STEP support"),
            "{m}"
        );
    }

    /// A cut that nobody wants any more stops instead of running to the
    /// end: with the flag already set, the kernel gives up at the first
    /// part it would cut. (Reported by the user: deleting a section view
    /// did not stop the renderer making the cut.)
    #[cfg(feature = "kernel")]
    #[test]
    fn a_cut_stops_when_it_is_cancelled() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let t = tempfile::tempdir().unwrap();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/step/plate.step");
        let flag: Cancel = std::sync::Arc::new(AtomicBool::new(true));
        let s =
            Step::new(t.path().to_path_buf(), Backend::InProcess).with_cancel(Some(flag.clone()));
        assert!(s.cancelled());
        let req = SectionRequest {
            plane: project::SectionPlane {
                origin: [20.0, 0.0, 0.0],
                normal: [1.0, 0.0, 0.0],
            },
            parts: vec![0],
            excluded: Vec::new(),
            fail: Vec::new(),
        };
        let e = s
            .section(&path, "k", &req, [0.0, 0.0, 1.0], &mut |_| {})
            .unwrap_err();
        assert!(matches!(e, StepError::Cancelled { .. }), "{e:?}");
        assert!(e.to_string().contains("plate.step"), "{e}");
        // Nothing of a cancelled run is cached.
        let views = t.path().join("step").join("views");
        let n = std::fs::read_dir(&views)
            .map(|d| d.filter_map(Result::ok).count())
            .unwrap_or(0);
        assert_eq!(n, 0, "a cancelled cut was written to the cache");
        // With the flag cleared the same request goes through.
        flag.store(false, Ordering::Relaxed);
        let r = s.section(&path, "k", &req, [0.0, 0.0, 1.0], &mut |_| {});
        assert!(r.is_ok(), "{r:?}");
    }

    #[test]
    fn worker_arguments_are_recognised() {
        assert_eq!(worker_main(&["kdraft".into(), "x".into()]), None);
        // An unknown job ends with an error code.
        let r = worker_main(&[
            "kdraft".into(),
            WORKER_ARG.into(),
            "nope".into(),
            "o".into(),
            "f".into(),
            "c".into(),
        ]);
        assert_eq!(r, Some(2));
    }
}

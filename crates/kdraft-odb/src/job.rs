//! An opened job: files, info, matrix, steps; readers of a step's data.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::eda::{components, Component, EdaData};
use crate::error::{OdbError, R};
use crate::features::{self, Features};
use crate::geom::Contour;
use crate::matrix::{Info, LayerType, Matrix};
use crate::step::{attrlist, tools, Font, StepHeader, Tool};
use crate::text::Units;
use crate::vfs::{Container, Vfs};

pub struct Job {
    pub path: PathBuf,
    pub vfs: Vfs,
    pub info: Info,
    pub matrix: Matrix,
    /// blake3 of the archive file, or of the directory's paths and files.
    pub hash: [u8; 32],
}

/// Why a step is (or is not) the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepInfo {
    pub name: String,
    /// Steps it repeats (step-and-repeat).
    pub repeats: Vec<String>,
    /// Steps that repeat it.
    pub repeated_by: Vec<String>,
}

/// The board step of a job.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum StepChoice {
    /// One clear candidate.
    One(String),
    /// Several candidates: the user chooses.
    Ask(Vec<String>),
}

impl Job {
    /// Opens a job directory or archive.
    pub fn open(path: &Path) -> R<Job> {
        let vfs = Vfs::open(path)?;
        let hash = fingerprint(path)?;
        Job::from_vfs(path, vfs, hash)
    }

    /// The step to read as the board: `step` when given (any case), else
    /// [`Job::choose_step`]; [`OdbError::ChooseStep`] when that is not
    /// clear.
    pub fn board_step(&self, step: Option<&str>) -> R<String> {
        let names = || self.steps().into_iter().map(|s| s.name).collect::<Vec<_>>();
        match step {
            Some(s) => names()
                .into_iter()
                .find(|n| n.eq_ignore_ascii_case(s))
                .ok_or_else(|| OdbError::NoStep {
                    step: s.to_string(),
                    steps: names(),
                }),
            None => match self.choose_step() {
                StepChoice::One(s) => Ok(s),
                StepChoice::Ask(v) => Err(OdbError::ChooseStep(v)),
            },
        }
    }

    pub fn from_vfs(path: &Path, vfs: Vfs, hash: [u8; 32]) -> R<Job> {
        let info = match vfs.read_text("misc/info")? {
            Some(t) => Info::parse(&vfs.display_name("misc/info"), &t)?,
            None => Info::default(),
        };
        let mt = vfs
            .read_text("matrix/matrix")?
            .ok_or_else(|| OdbError::NotAJob("no matrix/matrix".into()))?;
        let matrix = Matrix::parse(&vfs.display_name("matrix/matrix"), &mt)?;
        Ok(Job {
            path: path.to_path_buf(),
            vfs,
            info,
            matrix,
            hash,
        })
    }

    pub fn units(&self) -> Units {
        self.info.default_units()
    }

    fn step_dir(&self, step: &str) -> String {
        format!("steps/{}", step.to_ascii_lowercase())
    }

    fn layer_dir(&self, step: &str, layer: &str) -> String {
        format!(
            "{}/layers/{}",
            self.step_dir(step),
            layer.to_ascii_lowercase()
        )
    }

    pub fn has_step(&self, step: &str) -> bool {
        self.vfs
            .subdirs("steps")
            .iter()
            .any(|s| s.eq_ignore_ascii_case(step))
    }

    pub fn step_header(&self, step: &str) -> R<StepHeader> {
        let p = format!("{}/stephdr", self.step_dir(step));
        match self.vfs.read_text(&p)? {
            Some(t) => StepHeader::parse(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok(StepHeader::default()),
        }
    }

    /// Steps with their step-and-repeat relations, matrix order.
    pub fn steps(&self) -> Vec<StepInfo> {
        let mut out: Vec<StepInfo> = self
            .matrix
            .steps
            .iter()
            .map(|s| StepInfo {
                name: s.name.clone(),
                repeats: self
                    .step_header(&s.name)
                    .map(|h| {
                        let mut v: Vec<String> = h.repeats.into_iter().map(|r| r.name).collect();
                        v.dedup();
                        v
                    })
                    .unwrap_or_default(),
                repeated_by: Vec::new(),
            })
            .collect();
        let pairs: Vec<(String, String)> = out
            .iter()
            .flat_map(|s| s.repeats.iter().map(move |r| (r.clone(), s.name.clone())))
            .collect();
        for (child, parent) in pairs {
            if let Some(s) = out.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&child)) {
                s.repeated_by.push(parent);
            }
        }
        out
    }

    /// The board step: the only step; else the steps that repeat nothing
    /// (preferring ones that other steps repeat); else ask.
    pub fn choose_step(&self) -> StepChoice {
        let steps = self.steps();
        if steps.len() == 1 {
            return StepChoice::One(steps[0].name.clone());
        }
        let leaves: Vec<&StepInfo> = steps.iter().filter(|s| s.repeats.is_empty()).collect();
        let repeated: Vec<&&StepInfo> = leaves
            .iter()
            .filter(|s| !s.repeated_by.is_empty())
            .collect();
        if repeated.len() == 1 {
            return StepChoice::One(repeated[0].name.clone());
        }
        if leaves.len() == 1 {
            return StepChoice::One(leaves[0].name.clone());
        }
        StepChoice::Ask(steps.into_iter().map(|s| s.name).collect())
    }

    /// The step outline (profile surface contours).
    pub fn profile(&self, step: &str) -> R<Vec<Contour>> {
        let p = format!("{}/profile", self.step_dir(step));
        match self.vfs.read_text(&p)? {
            Some(t) => features::profile(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok(Vec::new()),
        }
    }

    /// Features of a layer (empty when the layer has no file).
    pub fn features(&self, step: &str, layer: &str) -> R<Features> {
        let p = format!("{}/features", self.layer_dir(step, layer));
        match self.vfs.read_text(&p)? {
            Some(t) => features::parse(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok(Features::default()),
        }
    }

    /// Features of a user-defined symbol.
    pub fn symbol_features(&self, name: &str) -> R<Option<Features>> {
        let p = format!("symbols/{}/features", name.to_ascii_lowercase());
        match self.vfs.read_text(&p)? {
            Some(t) => Ok(Some(features::parse(
                &self.vfs.display_name(&p),
                &t,
                self.units(),
            )?)),
            None => Ok(None),
        }
    }

    pub fn tools(&self, step: &str, layer: &str) -> R<Vec<Tool>> {
        let p = format!("{}/tools", self.layer_dir(step, layer));
        match self.vfs.read_text(&p)? {
            Some(t) => tools(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok(Vec::new()),
        }
    }

    pub fn layer_attrs(
        &self,
        step: &str,
        layer: &str,
    ) -> R<(Option<Units>, BTreeMap<String, String>)> {
        let p = format!("{}/attrlist", self.layer_dir(step, layer));
        Ok(self
            .vfs
            .read_text(&p)?
            .map(|t| attrlist(&t))
            .unwrap_or_default())
    }

    pub fn step_attrs(&self, step: &str) -> R<(Option<Units>, BTreeMap<String, String>)> {
        let p = format!("{}/attrlist", self.step_dir(step));
        Ok(self
            .vfs
            .read_text(&p)?
            .map(|t| attrlist(&t))
            .unwrap_or_default())
    }

    pub fn eda(&self, step: &str) -> R<EdaData> {
        let p = format!("{}/eda/data", self.step_dir(step));
        match self.vfs.read_text(&p)? {
            Some(t) => EdaData::parse(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok(EdaData::default()),
        }
    }

    /// Components of the top (`bottom == false`) or bottom layer.
    pub fn components(&self, step: &str, bottom: bool) -> R<(Vec<Component>, Vec<String>)> {
        let layer = self
            .matrix
            .layers
            .iter()
            .filter(|l| l.kind == LayerType::Component)
            .find(|l| {
                let n = l.name.to_ascii_lowercase();
                if bottom {
                    n.contains("bot")
                } else {
                    n.contains("top")
                }
            })
            .map(|l| l.name.clone())
            .unwrap_or_else(|| if bottom { "comp_+_bot" } else { "comp_+_top" }.to_string());
        let p = format!("{}/components", self.layer_dir(step, &layer));
        match self.vfs.read_text(&p)? {
            Some(t) => components(&self.vfs.display_name(&p), &t, self.units()),
            None => Ok((Vec::new(), Vec::new())),
        }
    }

    /// The step's first BOM (`boms/<name>/bom`, names in order), with its
    /// name.
    pub fn bom(&self, step: &str) -> R<Option<(String, crate::bom::Bom)>> {
        let dir = format!("{}/boms", self.step_dir(step));
        let mut names = self.vfs.subdirs(&dir);
        names.sort();
        for n in names {
            let p = format!("{dir}/{n}/bom");
            if let Some(t) = self.vfs.read_text(&p)? {
                return Ok(Some((
                    n,
                    crate::bom::Bom::parse(&self.vfs.display_name(&p), &t),
                )));
            }
        }
        Ok(None)
    }

    pub fn font(&self) -> R<Option<Font>> {
        Ok(self
            .vfs
            .read_text("fonts/standard")?
            .map(|t| Font::parse(&t)))
    }
}

/// `kdraft inspect` of a job.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub file: String,
    pub container: Container,
    pub root: String,
    pub hash: String,
    pub name: Option<String>,
    pub version: String,
    pub units: Units,
    pub source: Option<String>,
    pub save_app: Option<String>,
    pub steps: Vec<StepInfo>,
    pub board_step: Option<String>,
    pub layers: Vec<LayerRow>,
    pub board: Option<BoardSummary>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayerRow {
    pub row: i64,
    pub name: String,
    pub context: &'static str,
    pub kind: String,
    pub polarity: &'static str,
    pub span: Option<String>,
    pub features: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardSummary {
    pub step: String,
    /// Bounding box of the outline, mm.
    pub size: Option<(f64, f64)>,
    /// Where that outline came from.
    pub outline: kdraft_board::OutlineSource,
    pub copper_layers: usize,
    pub components_top: usize,
    pub components_bottom: usize,
    pub not_populated: usize,
    pub packages: usize,
    pub nets: usize,
    pub drill_layers: usize,
    pub holes: usize,
    pub drill_sizes: usize,
    /// Part fields the components carry (PRP records and BOM DATA): what
    /// a BOM column can be filled from or grouped by.
    pub bom_fields: Vec<String>,
    /// True when no component carries a value of its own, so a BOM's
    /// VALUE column is filled from a field (see `kdraft_board::bom`).
    pub no_component_value: bool,
}

impl Job {
    pub fn summary(&self, step: Option<&str>) -> Summary {
        let mut warnings = Vec::new();
        let steps = self.steps();
        let board_step = match step {
            Some(s) => Some(s.to_string()),
            None => match self.choose_step() {
                StepChoice::One(s) => Some(s),
                StepChoice::Ask(v) => {
                    warnings.push(format!(
                        "several board step candidates ({}); choose one with --step",
                        v.join(", ")
                    ));
                    None
                }
            },
        };
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut board = None;
        if let Some(s) = &board_step {
            let mut holes = 0;
            let mut sizes: Vec<i64> = Vec::new();
            let mut drill_layers = 0;
            for l in &self.matrix.layers {
                match self.features(s, &l.name) {
                    Ok(f) => {
                        warnings.extend(f.warnings.iter().take(5).cloned());
                        counts.insert(l.name.clone(), f.features.len());
                        if l.kind == LayerType::Drill && l.board {
                            // Holes (pads) and slots (lines), as the board
                            // model reads them.
                            drill_layers += 1;
                            holes += f
                                .features
                                .iter()
                                .filter(|x| {
                                    matches!(
                                        x.shape,
                                        features::Shape::Pad { .. } | features::Shape::Line { .. }
                                    )
                                })
                                .count();
                        }
                    }
                    Err(e) => warnings.push(e.to_string()),
                }
                if l.kind == LayerType::Drill {
                    if let Ok(t) = self.tools(s, &l.name) {
                        for tool in t {
                            if let Some(d) = tool.finish.or(tool.drill) {
                                sizes.push((d * 1000.0).round() as i64);
                            }
                        }
                    }
                }
            }
            sizes.sort_unstable();
            sizes.dedup();
            let profile = self.profile(s).unwrap_or_else(|e| {
                warnings.push(e.to_string());
                Vec::new()
            });
            let (top, w1) = self.components(s, false).unwrap_or_else(|e| {
                warnings.push(e.to_string());
                (Vec::new(), Vec::new())
            });
            let (bot, w2) = self.components(s, true).unwrap_or_else(|e| {
                warnings.push(e.to_string());
                (Vec::new(), Vec::new())
            });
            warnings.extend(w1.into_iter().chain(w2).take(5));
            // The profile is only the board's shape when the job's own
            // content agrees (see `outline.rs`).
            let parts: Vec<kdraft_board::geom::Point> =
                top.iter().chain(&bot).map(|c| c.at).collect();
            let choice = crate::outline::choose(self, s, profile, &parts, None);
            warnings.extend(choice.notes.iter().cloned());
            let bb = crate::geom::bbox(&choice.contours);
            let eda = self.eda(s).unwrap_or_else(|e| {
                warnings.push(e.to_string());
                EdaData::default()
            });
            warnings.extend(eda.warnings.iter().take(5).cloned());
            board = Some(BoardSummary {
                step: s.clone(),
                size: bb.map(|b| (b.width(), b.height())),
                outline: choice.source,
                copper_layers: self.matrix.copper().len(),
                components_top: top.len(),
                components_bottom: bot.len(),
                not_populated: top.iter().chain(&bot).filter(|c| c.not_populated()).count(),
                packages: eda.packages.len(),
                nets: eda.nets.len(),
                drill_layers,
                holes,
                drill_sizes: sizes.len(),
                bom_fields: {
                    let mut f: Vec<String> = Vec::new();
                    for c in top.iter().chain(&bot) {
                        for k in c.props.keys().chain(c.bom.iter().map(|(k, _)| k)) {
                            if !f.contains(k) {
                                f.push(k.clone());
                            }
                        }
                    }
                    f
                },
                no_component_value: top.iter().chain(&bot).all(|c| c.part.trim().is_empty()),
            });
        }
        let layers = self
            .matrix
            .layers
            .iter()
            .map(|l| LayerRow {
                row: l.row,
                name: l.name.clone(),
                context: if l.board { "BOARD" } else { "MISC" },
                kind: l.type_name.to_ascii_uppercase(),
                polarity: if l.negative { "NEGATIVE" } else { "POSITIVE" },
                span: matches!(l.kind, LayerType::Drill | LayerType::Rout).then(|| {
                    format!(
                        "{}..{}",
                        l.start.clone().unwrap_or_else(|| "first".into()),
                        l.end.clone().unwrap_or_else(|| "last".into())
                    )
                }),
                features: counts.get(&l.name).copied(),
            })
            .collect();
        Summary {
            file: self.path.display().to_string(),
            container: self.vfs.container,
            root: self.vfs.root.clone(),
            hash: self.hash.iter().map(|b| format!("{b:02x}")).collect(),
            name: self.info.name.clone(),
            version: self.info.version(),
            units: self.units(),
            source: self.info.source.clone(),
            save_app: self.info.save_app.clone(),
            steps,
            board_step,
            layers,
            board,
            warnings,
        }
    }
}

impl Summary {
    pub fn text(&self) -> String {
        use std::fmt::Write;
        let mut s = String::new();
        let opt = |o: &Option<String>| o.clone().unwrap_or_else(|| "-".into());
        let _ = writeln!(s, "file:        {}", self.file);
        let _ = writeln!(s, "hash:        {}", self.hash);
        let _ = writeln!(
            s,
            "format:      ODB++ {} ({:?}{}), units {}",
            self.version,
            self.container,
            if self.root.is_empty() {
                String::new()
            } else {
                format!(", job folder {}", self.root)
            },
            self.units.as_str()
        );
        let _ = writeln!(s, "job:         {}", opt(&self.name));
        let _ = writeln!(
            s,
            "source:      {}; saved by {}",
            opt(&self.source),
            opt(&self.save_app)
        );
        for st in &self.steps {
            let mut rel = String::new();
            if !st.repeats.is_empty() {
                rel.push_str(&format!(" repeats {}", st.repeats.join(", ")));
            }
            if !st.repeated_by.is_empty() {
                rel.push_str(&format!(" repeated by {}", st.repeated_by.join(", ")));
            }
            let mark = if self.board_step.as_deref() == Some(st.name.as_str()) {
                " (board)"
            } else {
                ""
            };
            let _ = writeln!(s, "step:        {}{mark}{rel}", st.name);
        }
        if let Some(b) = &self.board {
            if let Some((w, h)) = b.size {
                let _ = writeln!(
                    s,
                    "size:        {w:.2} x {h:.2} mm (step {}, from {})",
                    b.step,
                    b.outline.as_text()
                );
            }
            let _ = writeln!(
                s,
                "layers:      {} copper, {} in the matrix",
                b.copper_layers,
                self.layers.len()
            );
            let _ = writeln!(
                s,
                "components:  {} (top {}, bottom {}); not populated {}; {} packages",
                b.components_top + b.components_bottom,
                b.components_top,
                b.components_bottom,
                b.not_populated,
                b.packages
            );
            let _ = writeln!(s, "nets:        {}", b.nets);
            let _ = writeln!(
                s,
                "bom fields:  {}",
                if b.bom_fields.is_empty() {
                    "none".to_string()
                } else {
                    b.bom_fields.join(", ")
                }
            );
            if b.no_component_value {
                let _ = writeln!(
                    s,
                    "             no component carries a value of its own; a BOM's VALUE column is filled from a field"
                );
            }
            let _ = writeln!(
                s,
                "holes:       {} on {} drill layers; {} tool sizes",
                b.holes, b.drill_layers, b.drill_sizes
            );
        }
        let _ = writeln!(s, "matrix:");
        for l in &self.layers {
            let _ = writeln!(
                s,
                "  {:>3} {:<28} {:<5} {:<13} {:<8}{}{}",
                l.row,
                l.name,
                l.context,
                l.kind,
                l.polarity,
                l.span
                    .as_ref()
                    .map(|x| format!(" span {x}"))
                    .unwrap_or_default(),
                l.features
                    .map(|n| format!(" {n} features"))
                    .unwrap_or_default()
            );
        }
        for w in &self.warnings {
            let _ = writeln!(s, "warning:     {w}");
        }
        s
    }
}

/// Content hash of a job: blake3 of an archive file, or of a folder's
/// paths and files. Changes whenever the job does.
pub fn fingerprint(path: &Path) -> R<[u8; 32]> {
    if path.is_dir() {
        Vfs::fingerprint_dir(path)
    } else {
        let b = std::fs::read(path).map_err(|source| OdbError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(*blake3::hash(&b).as_bytes())
    }
}

/// Whether a path looks like an ODB++ job (a directory with
/// matrix/matrix, or an archive that contains one).
pub fn is_job(path: &Path) -> bool {
    if path.is_dir() {
        return Vfs::open(path).is_ok();
    }
    let ext = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    (ext.ends_with(".tgz")
        || ext.ends_with(".tar.gz")
        || ext.ends_with(".tar")
        || ext.ends_with(".zip"))
        && Vfs::open(path).is_ok()
}

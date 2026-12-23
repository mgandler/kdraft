//! Background jobs of the editor: rasterising thumbnails, sheets and items,
//! file IO, kicad-cli discovery and plots. Everything here runs off the UI
//! thread; results carry the key they were made for so stale ones can be
//! dropped.

use std::path::PathBuf;
use std::sync::Arc;

use kdraft_board::geom::{BBox, Point};
use kdraft_board::Board;
use kdraft_doc::{Document, Id, Item, Page};
use kdraft_engine::pipeline::{self, Plots, RenderInputs};
use kdraft_engine::Session;
use kdraft_render::dl::Color;
use kdraft_render::raster::{self, Target};
use kdraft_source::{Cache, CommandRunner, FileBoardSource, KicadCli, SystemRunner};

use crate::camera;

/// Content hash used as cache key.
pub type Key = [u8; 32];

fn hash_debug(parts: &[&dyn std::fmt::Debug]) -> Key {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(format!("{p:?}").as_bytes());
        h.update(&[0]);
    }
    *h.finalize().as_bytes()
}

/// Key of an item's appearance, independent of where it sits on the
/// sheet: the item moved to its reference point at the origin, plus what
/// else its rendering depends on.
pub fn item_key(item: &Item, doc: &Document, inputs_gen: &Key) -> Key {
    let mut it = item.clone();
    if let Some(p) = it.position() {
        it.translate(-p.x, -p.y);
    }
    // Dimensions and callouts are drawn through their view, and callouts
    // show note or BOM numbers: those are part of the key.
    let view = match item {
        Item::Dimension(d) => d.view.clone(),
        Item::Callout(c) => c.view.clone(),
        _ => None,
    };
    let deps: Vec<&Item> = match item {
        Item::Dimension(_) | Item::Callout(_) => doc
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .filter(|i| {
                (view.is_some() && i.id() == view.as_ref())
                    || (matches!(item, Item::Callout(_))
                        && matches!(i, Item::NoteList(_) | Item::Table(_)))
            })
            .collect(),
        // A net legend lists the groups that views on its page show.
        Item::Table(t) if t.kind == kdraft_doc::TableKind::NetLegend => doc
            .pages
            .iter()
            .filter(|p| p.items.iter().any(|i| i.id() == item.id()))
            .flat_map(|p| p.items.iter())
            .filter(|i| matches!(i, Item::View(_)))
            .collect(),
        _ => Vec::new(),
    };
    // Net groups colour copper of views and fill legends.
    let groups = match item {
        Item::View(v) if v.shows_copper() => doc.net_groups(),
        Item::Table(t) if t.kind == kdraft_doc::TableKind::NetLegend => doc.net_groups(),
        _ => Vec::new(),
    };
    // A model view shows the cutting lines of its sections, and a section
    // is cut along its parent's drawing plane.
    let sections: Vec<String> = match item {
        Item::View(v) if v.kind == kdraft_doc::ViewKind::Model => {
            let views = || {
                doc.pages
                    .iter()
                    .flat_map(|p| p.items.iter())
                    .filter_map(|i| match i {
                        Item::View(o) => Some(o),
                        _ => None,
                    })
            };
            let mut s: Vec<String> = views()
                .filter_map(|o| o.section())
                .filter(|sec| sec.parent == v.id.0)
                .map(|sec| {
                    format!(
                        "{:?} {:?} {} {} {} {:?}",
                        sec.from, sec.to, sec.letter, sec.flip, sec.offset, sec.color
                    )
                })
                .collect();
            if let Some(sec) = v.section() {
                s.extend(
                    views()
                        .filter(|o| o.id.0 == sec.parent)
                        .map(|o| format!("parent {:?} {}", o.model_view(), o.rotation)),
                );
            }
            s
        }
        _ => Vec::new(),
    };
    hash_debug(&[&it, &doc.styles, &deps, &groups, &sections, inputs_gen])
}

/// Key of a page's drawing sheet.
pub fn sheet_key(doc: &Document, index: usize, inputs_gen: &Key) -> Key {
    let p: &Page = &doc.pages[index];
    hash_debug(&[
        &p.size,
        &p.title,
        &p.sheet,
        &doc.sheet,
        &index,
        &doc.pages.len(),
        &doc.styles,
        inputs_gen,
    ])
}

/// Key of a whole page (thumbnails).
pub fn page_key(doc: &Document, index: usize, inputs_gen: &Key) -> Key {
    hash_debug(&[
        &doc.pages[index],
        &doc.net_groups(),
        &index,
        &doc.pages.len(),
        &doc.styles,
        &doc.sheet,
        inputs_gen,
    ])
}

/// Key of the render inputs besides the document: board, plots, sheets.
pub fn inputs_key(board: Option<&Board>, plots_gen: u64, sheet_gen: u64, pictures: &Key) -> Key {
    hash_debug(&[&board.map(|b| b.hash.0), &plots_gen, &sheet_gen, pictures])
}

#[derive(Debug, Clone)]
pub enum RasterWhat {
    /// Whole page, for the pages panel.
    Thumb { page: Id },
    /// Drawing sheet of a page at canvas resolution.
    Sheet { page: Id },
    /// One item at canvas resolution.
    Item { item: Box<Item> },
}

pub struct RasterJob {
    pub inputs: Arc<RenderInputs>,
    /// Document revision `inputs` was made from; comes back with the
    /// result.
    pub rev: u64,
    pub what: RasterWhat,
    pub key: Key,
    /// Zoom bucket (canvas) or a fixed size (thumbs).
    pub bucket: i32,
    pub pixels_per_point: f64,
    /// Thumbnail width, pixels.
    pub thumb_width: f64,
    /// Largest texture side the GPU accepts, pixels.
    pub max_side: f64,
}

pub struct RasterOut {
    pub key: Key,
    /// Document revision the picture was made from.
    pub rev: u64,
    pub bucket: i32,
    pub rgba: Vec<u8>,
    /// The pixels as egui's image, made on the worker by
    /// [`run_raster_image`] (the editor's thread only uploads it).
    pub image: Option<eframe::egui::ColorImage>,
    pub size: [usize; 2],
    /// Sheet region the image covers.
    pub region: BBox,
    /// Reference point of the item when rendered (items only).
    pub at: Option<Point>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    /// The page or item is not in the job's document any more (deleted
    /// while the job waited): an expected race, dropped quietly.
    pub gone: bool,
    /// The job was cancelled while it ran: the result is worthless, but
    /// says nothing about the picture that is on screen.
    pub cancelled: bool,
}

fn grow(b: BBox, d: f64) -> BBox {
    BBox {
        min: Point::new(b.min.x - d, b.min.y - d),
        max: Point::new(b.max.x + d, b.max.y + d),
    }
}

/// [`run_raster`] with the pixels converted to egui's image on the
/// calling (worker) thread: the conversion of a 4096 pixel raster takes
/// tens of milliseconds and must not land in a frame.
pub fn run_raster_image(j: RasterJob, cancel: &crate::worker::Cancel) -> RasterOut {
    let mut out = run_raster_with(j, Some(cancel));
    if out.size[0] > 0 && out.size[1] > 0 && out.error.is_none() {
        out.image = Some(eframe::egui::ColorImage::from_rgba_premultiplied(
            out.size, &out.rgba,
        ));
        out.rgba = Vec::new();
    }
    out
}

pub fn run_raster(j: RasterJob) -> RasterOut {
    run_raster_with(j, None)
}

/// [`run_raster`] with the job's cancel flag: a model view's cut asks
/// it between parts and stops as soon as it can. A cancelled job's
/// result is marked `cancelled`, so the editor drops it without a word.
pub fn run_raster_with(j: RasterJob, cancel: Option<&crate::worker::Cancel>) -> RasterOut {
    let Some(c) = cancel else {
        return run_raster_inner(j);
    };
    let mut out = kdraft_engine::models::with_cancel(Arc::clone(c), || run_raster_inner(j));
    if c.load(std::sync::atomic::Ordering::Relaxed) {
        out.cancelled = true;
    }
    out
}

fn run_raster_inner(j: RasterJob) -> RasterOut {
    let fonts = Arc::clone(&j.inputs.fonts);
    let mut out = RasterOut {
        key: j.key,
        rev: j.rev,
        bucket: j.bucket,
        rgba: Vec::new(),
        image: None,
        size: [0, 0],
        region: BBox::from_point(Point::ORIGIN),
        at: None,
        warnings: Vec::new(),
        error: None,
        gone: false,
        cancelled: false,
    };
    let index = |id: &Id| j.inputs.doc.pages.iter().position(|p| &p.id == id);
    let (items, region, ppm, background) = match &j.what {
        RasterWhat::Thumb { page } => {
            let Some((pl, w)) = index(page).and_then(|i| j.inputs.render_page(i)) else {
                out.gone = true;
                return out;
            };
            out.warnings = w;
            let region = BBox {
                min: Point::ORIGIN,
                max: Point::new(pl.width, pl.height),
            };
            let ppm = j.thumb_width / pl.width.max(1.0);
            (pl.items, region, ppm, Some(Color::WHITE))
        }
        RasterWhat::Sheet { page } => {
            let Some(i) = index(page) else {
                out.gone = true;
                return out;
            };
            let Some((items, w)) = j.inputs.render_sheet(i) else {
                out.gone = true;
                return out;
            };
            out.warnings = w;
            let p = &j.inputs.doc.pages[i];
            let region = BBox {
                min: Point::ORIGIN,
                max: Point::new(p.size.width, p.size.height),
            };
            let ppm = camera::texture_ppm_max(&region, j.bucket, j.pixels_per_point, j.max_side);
            (items, region, ppm, Some(Color::WHITE))
        }
        RasterWhat::Item { item } => {
            let (items, w) = j.inputs.render_item(item);
            out.warnings = w;
            out.at = item.position();
            let Some(b) = kdraft_render::dl::items_bbox(&items, &fonts) else {
                // Nothing visible: an empty image at the item's position.
                out.region = BBox::from_point(out.at.unwrap_or(Point::ORIGIN));
                return out;
            };
            let region = grow(b, 0.5);
            let ppm = camera::texture_ppm_max(&region, j.bucket, j.pixels_per_point, j.max_side);
            (items, region, ppm, None)
        }
    };
    out.region = region;
    match raster::render(
        &items,
        &Target {
            region,
            px_per_mm: ppm,
            background,
        },
        &fonts,
    ) {
        Ok(p) => {
            out.size = [p.width() as usize, p.height() as usize];
            out.rgba = p.take();
        }
        Err(e) => out.error = Some(e.to_string()),
    }
    out
}

static RUNNER: std::sync::Mutex<Option<Arc<dyn CommandRunner>>> = std::sync::Mutex::new(None);

/// Replaces the program runner for kicad-cli (the fixture runner for
/// headless screenshots); kicad-cli is then the stand-in at
/// `/fake/kicad-cli` instead of a discovered one.
pub fn set_runner(r: Arc<dyn CommandRunner>) {
    if let Ok(mut g) = RUNNER.lock() {
        *g = Some(r);
    }
}

/// The runner in use and whether it is a stand-in.
pub fn runner() -> (Arc<dyn CommandRunner>, bool) {
    match RUNNER.lock().ok().and_then(|g| g.clone()) {
        Some(r) => (r, true),
        None => (Arc::new(SystemRunner), false),
    }
}

/// File and kicad-cli jobs (one thread: they are IO bound and ordered).
pub enum IoJob {
    Open(PathBuf),
    NewForBoard {
        board: PathBuf,
        /// Fetches the schematic BOM for the BOM pages when given.
        kicad: Option<KicadCli>,
        /// The user's document defaults and default palette.
        defaults: Box<kdraft_source::settings::DocDefaults>,
        palette: Option<kdraft_doc::palette::Palette>,
        /// The ODB++ step the user chose (`None`: the obvious one).
        step: Option<String>,
    },
    Save {
        path: PathBuf,
        text: String,
        rev: u64,
    },
    Export {
        inputs: Arc<RenderInputs>,
        path: PathBuf,
        format: pipeline::Format,
    },
    LoadBoard(PathBuf, kdraft_doc::BoardFormat),
    /// A new document for a STEP model (no board).
    NewForModel {
        path: PathBuf,
        defaults: Box<kdraft_source::settings::DocDefaults>,
    },
    /// Reads a STEP model into the cache (the editor then adds it).
    ImportModel(PathBuf),
    /// Reads a changed STEP model of the document into the cache.
    ReloadModel(PathBuf),
    WriteSettings {
        path: PathBuf,
        text: String,
        /// Shared sections (kicad, documents, palettes) to write too.
        shared: Option<serde_json::Map<String, serde_json::Value>>,
    },
    /// Size of a cache folder, bytes.
    CacheSize(PathBuf),
    /// Deletes a cache folder.
    ClearCache(PathBuf),
}

pub enum IoOut {
    Opened(Result<Box<Session>, String>),
    /// A STEP model is in the cache (or why not).
    ModelImported(PathBuf, Result<(), String>),
    /// An ODB++ job without an obvious board step: the candidates.
    ChooseStep(PathBuf, Vec<String>),
    Saved(Result<(PathBuf, u64), String>),
    Exported(Result<(PathBuf, Vec<String>), String>),
    Board(PathBuf, Result<Box<Board>, String>),
    SettingsWritten(Result<(), String>),
    CacheSize(PathBuf, u64),
    CacheCleared(Result<PathBuf, String>),
}

/// Where a new document for a board source is saved: next to it with the
/// extension `.kdraft` (`job.tgz` and `job.tar.gz` give `job.kdraft`, a
/// job folder `folder.kdraft` beside it).
pub fn doc_path_for(board: &std::path::Path) -> PathBuf {
    let name = board
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    let stem = [
        ".tar.gz",
        ".tgz",
        ".tar",
        ".zip",
        ".kicad_pcb",
        ".step",
        ".stp",
    ]
    .iter()
    .find_map(|e| lower.ends_with(e).then(|| &name[..name.len() - e.len()]))
    .unwrap_or(&name);
    board.with_file_name(format!("{stem}.kdraft"))
}

pub fn run_io(j: IoJob, _cancel: &crate::worker::Cancel) -> IoOut {
    match j {
        IoJob::Open(p) => IoOut::Opened(
            Session::open(&p)
                .map(Box::new)
                .map_err(|e| format!("{}: {e}", p.display())),
        ),
        IoJob::NewForBoard {
            board,
            kicad,
            defaults,
            palette,
            step,
        } => {
            let doc = doc_path_for(&board);
            let format = match kdraft_source::detect_format(&board) {
                kdraft_doc::BoardFormat::Odb { .. } => kdraft_doc::BoardFormat::Odb {
                    step,
                    outline: None,
                },
                f => f,
            };
            let kicad = kicad.filter(|_| kdraft_source::Capabilities::of(&format).schematic_bom);
            let bom = kicad.and_then(|cli| {
                let k = pipeline::Kicad {
                    cli,
                    runner: Arc::new(SystemRunner),
                };
                let mut notes = Vec::new();
                pipeline::fetch_bom(
                    &board,
                    None,
                    &k,
                    &pipeline::cache_dir(Some(&doc)),
                    &mut notes,
                )
            });
            match Session::new_for_source(&board, &format, Some(&doc), bom, &defaults, palette) {
                Ok(s) => IoOut::Opened(Ok(Box::new(s))),
                Err(e) => match e.step_candidates() {
                    Some(v) => IoOut::ChooseStep(board, v.to_vec()),
                    None => IoOut::Opened(Err(format!("{}: {e}", board.display()))),
                },
            }
        }
        IoJob::Save { path, text, rev } => IoOut::Saved(
            std::fs::write(&path, text)
                .map(|_| (path.clone(), rev))
                .map_err(|e| format!("writing {}: {e}", path.display())),
        ),
        IoJob::Export {
            inputs,
            path,
            format,
        } => IoOut::Exported(
            pipeline::export_inputs(&inputs, &path, format)
                .map(|r| (path.clone(), r.notes))
                .map_err(|e| format!("exporting {}: {e}", path.display())),
        ),
        IoJob::WriteSettings { path, text, shared } => {
            IoOut::SettingsWritten(crate::settings::write(&path, &text, shared.as_ref()))
        }
        IoJob::CacheSize(p) => IoOut::CacheSize(p.clone(), kdraft_source::settings::dir_size(&p)),
        IoJob::ClearCache(p) => IoOut::CacheCleared(match std::fs::remove_dir_all(&p) {
            Ok(()) => Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(p),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }),
        IoJob::NewForModel { path, defaults } => {
            let doc = doc_path_for(&path);
            IoOut::Opened(
                Session::new_for_model(&path, Some(&doc), &defaults)
                    .map(Box::new)
                    .map_err(|e| format!("{}: {e}", path.display())),
            )
        }
        IoJob::ImportModel(p) | IoJob::ReloadModel(p) => {
            let r = kdraft_engine::models::step()
                .import(&p, &mut |_| {})
                .map(|_| ())
                .map_err(|e| e.to_string());
            IoOut::ModelImported(p, r)
        }
        IoJob::LoadBoard(p, format) => {
            let r = kdraft_source::load_board(&p, &format)
                .map(Box::new)
                .map_err(|e| format!("{}: {e}", p.display()));
            IoOut::Board(p, r)
        }
    }
}

/// What a 3D render pass produced.
pub enum Render3dPass {
    Probe(Vec<u8>),
    Done(Arc<kdraft_render::render3d::Picture>),
}

/// kicad-cli jobs.
pub enum CliJob {
    /// Finds kicad-cli: KDRAFT_KICAD_CLI, then the setting, then the
    /// newest install; with the settings' extra variables.
    Discover {
        choice: kdraft_source::settings::CliChoice,
        vars: Vec<(String, String)>,
    },
    /// Lists the installs found (Settings > KiCad).
    ListInstalls,
    /// Runs `kicad-cli version` on a path (the Test button).
    TestCli(PathBuf),
    /// Schematic BOM through `kicad-cli sch export bom`.
    Bom {
        cli: KicadCli,
        board_path: PathBuf,
        board_hash: [u8; 32],
        cache: PathBuf,
    },
    Plots {
        cli: KicadCli,
        board_path: PathBuf,
        board: Arc<Board>,
        layers: Vec<kdraft_engine::pipeline::LayerNeed>,
        cache: PathBuf,
    },
    /// One pass of a 3D view's picture through `kicad-cli pcb render`:
    /// pass 1 the small probe, pass 2 (with the probe) the final picture.
    Render3d {
        cli: KicadCli,
        board_path: PathBuf,
        board_hash: [u8; 32],
        key: String,
        view: Box<kdraft_doc::View>,
        board_box: kdraft_board::geom::BBox,
        probe: Option<Vec<u8>>,
        cache: PathBuf,
    },
}

pub enum CliOut {
    Found(Result<(KicadCli, kdraft_source::CliSource), String>),
    Installs(Vec<kdraft_source::Install>),
    Tested(PathBuf, Result<String, String>),
    Bom {
        board_hash: [u8; 32],
        bom: Option<Arc<kdraft_board::bom::Bom>>,
        notes: Vec<String>,
    },
    Plots {
        board_hash: [u8; 32],
        layers: Vec<kdraft_engine::pipeline::LayerNeed>,
        plots: Option<Arc<Plots>>,
        notes: Vec<String>,
    },
    Render3d {
        board_hash: [u8; 32],
        key: String,
        view: Box<kdraft_doc::View>,
        board_box: kdraft_board::geom::BBox,
        result: Result<Render3dPass, String>,
    },
}

pub fn run_cli(j: CliJob, _cancel: &crate::worker::Cancel) -> CliOut {
    match j {
        CliJob::Discover { choice, vars } => {
            let (r, fake) = runner();
            let found = if fake {
                // The stand-in answers for any path; a custom path is
                // still shown as chosen.
                let p = match &choice {
                    kdraft_source::settings::CliChoice::Path(p) => p.clone(),
                    kdraft_source::settings::CliChoice::Auto => PathBuf::from("/fake/kicad-cli"),
                };
                KicadCli::probe(&p, r.as_ref()).map(|c| {
                    let src = if p == std::path::Path::new("/fake/kicad-cli") {
                        kdraft_source::CliSource::Auto
                    } else {
                        kdraft_source::CliSource::Setting
                    };
                    (c, src)
                })
            } else {
                kdraft_source::resolve(None, &choice, &kdraft_source::SystemEnvironment, r.as_ref())
            };
            CliOut::Found(
                found
                    .map(|(mut c, src)| {
                        c.vars = vars;
                        (c, src)
                    })
                    .map_err(|e| e.to_string()),
            )
        }
        CliJob::ListInstalls => {
            let (r, fake) = runner();
            CliOut::Installs(if fake {
                let p = PathBuf::from("/fake/kicad-cli");
                vec![kdraft_source::Install {
                    cli: KicadCli::probe(&p, r.as_ref()).ok(),
                    path: p,
                    error: None,
                }]
            } else {
                kdraft_source::list_installs(&kdraft_source::SystemEnvironment, r.as_ref())
            })
        }
        CliJob::TestCli(p) => {
            let (r, _) = runner();
            CliOut::Tested(
                p.clone(),
                KicadCli::probe(&p, r.as_ref())
                    .map(|c| c.version_string)
                    .map_err(|e| e.to_string()),
            )
        }
        CliJob::Bom {
            cli,
            board_path,
            board_hash,
            cache,
        } => {
            let k = pipeline::Kicad {
                cli,
                runner: runner().0,
            };
            let mut notes = Vec::new();
            let bom = pipeline::fetch_bom(&board_path, None, &k, &cache, &mut notes);
            CliOut::Bom {
                board_hash,
                bom,
                notes,
            }
        }
        CliJob::Plots {
            cli,
            board_path,
            board,
            layers,
            cache,
        } => {
            let src = FileBoardSource::new(&board_path, cli, runner().0, Cache::new(&cache));
            let mut notes = Vec::new();
            let plots = pipeline::fetch_plots(&layers, &src, &board, &mut notes).map(Arc::new);
            CliOut::Plots {
                board_hash: board.hash.0,
                layers,
                plots,
                notes,
            }
        }
        CliJob::Render3d {
            cli,
            board_path,
            board_hash,
            key,
            view,
            board_box,
            probe,
            cache,
        } => {
            let src = FileBoardSource::new(&board_path, cli, runner().0, Cache::new(&cache));
            let dir = board_path.parent();
            let run = |j: &kdraft_source::jobs::RenderJob| -> Result<Vec<u8>, String> {
                let job = j.job(src.path(), src.cli()).map_err(|e| e.to_string())?;
                let p = src.run_job(&job).map_err(|e| e.to_string())?;
                std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
            };
            let result = match probe {
                None => run(&pipeline::probe_job(&view, board_box, dir)).map(Render3dPass::Probe),
                Some(p) => pipeline::final_job(&view, board_box, dir, &p).and_then(|(j, z)| {
                    let png = run(&j)?;
                    let pic = pipeline::finish_render(&view, board_box, &png, z)?;
                    if z > 1.0001 && pic.note.contains("touches the edge") {
                        let png = run(&kdraft_source::jobs::RenderJob { zoom: None, ..j })?;
                        pipeline::finish_render(&view, board_box, &png, 1.0)
                    } else {
                        Ok(pic)
                    }
                    .map(|p| Render3dPass::Done(Arc::new(p)))
                }),
            };
            CliOut::Render3d {
                board_hash,
                key,
                view,
                board_box,
                result,
            }
        }
    }
}

/// Ids of items on a page that have an id.
pub fn item_ids(page: &Page) -> Vec<Id> {
    page.items.iter().filter_map(|i| i.id().cloned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kicad9-minimal.kicad_pcb");
        Session::new_for_board(&p, None).unwrap()
    }

    #[test]
    fn opening_a_job_makes_a_document_and_reloads_it() {
        use std::path::Path;
        assert_eq!(
            doc_path_for(Path::new("/x/job.tar.gz")),
            Path::new("/x/job.kdraft")
        );
        assert_eq!(
            doc_path_for(Path::new("/x/Job.TGZ")),
            Path::new("/x/Job.kdraft")
        );
        assert_eq!(
            doc_path_for(Path::new("/x/b.kicad_pcb")),
            Path::new("/x/b.kdraft")
        );
        assert_eq!(
            doc_path_for(Path::new("/x/folder")),
            Path::new("/x/folder.kdraft")
        );
        let job =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/minimal");
        let nothing = crate::worker::Cancel::default();
        let out = run_io(
            IoJob::NewForBoard {
                board: job.clone(),
                kicad: None,
                defaults: Box::default(),
                palette: None,
                step: None,
            },
            &nothing,
        );
        let IoOut::Opened(Ok(s)) = out else {
            panic!("job did not open")
        };
        assert!(s.doc().source.format.is_odb());
        assert_eq!(s.board().unwrap().footprints.len(), 4);
        let f = s.board_state().format.clone();
        let IoOut::Board(_, Ok(b)) = run_io(IoJob::LoadBoard(job, f), &nothing) else {
            panic!("job did not reload")
        };
        assert_eq!(b.hash, s.board().unwrap().hash);
    }

    #[test]
    fn item_key_ignores_position_only() {
        let s = session();
        let d = s.doc();
        let g = [0u8; 32];
        let it = &d.pages[0].items[0];
        let mut moved = it.clone();
        moved.translate(12.0, -3.0);
        assert_eq!(item_key(it, d, &g), item_key(&moved, d, &g));
        let mut scaled = it.clone();
        if let Item::View(v) = &mut scaled {
            v.scale *= 2.0;
        }
        assert_ne!(item_key(it, d, &g), item_key(&scaled, d, &g));
        assert_ne!(item_key(it, d, &g), item_key(it, d, &[1u8; 32]));
    }

    /// A model view's picture holds the cutting lines of its sections: it
    /// is drawn again when a section is added, changed or deleted, but not
    /// when the section view is only moved or restyled.
    #[test]
    fn item_key_of_a_model_view_follows_its_sections() {
        use kdraft_doc::modelview::{ModelView, Section};
        let s = session();
        let mut d = s.doc().clone();
        let g = [0u8; 32];
        let Item::View(base) = d.pages[0].items[0].clone() else {
            panic!("the first item is a view")
        };
        let mut parent = base.clone();
        parent.id = kdraft_doc::Id::new_v4();
        parent.kind = kdraft_doc::ViewKind::Model;
        parent.set_model_view(&ModelView {
            model: "m1".into(),
            orientation: "front".into(),
            ..Default::default()
        });
        let mut section = parent.clone();
        section.id = kdraft_doc::Id::new_v4();
        section.set_section(&Section {
            parent: parent.id.0.clone(),
            from: [0.0, 5.0],
            to: [40.0, 5.0],
            letter: "A".into(),
            ..Default::default()
        });
        let p = Item::View(parent.clone());
        d.pages[0].items.push(p.clone());
        let alone = item_key(&p, &d, &g);
        d.pages[0].items.push(Item::View(section.clone()));
        let cut = item_key(&p, &d, &g);
        assert_ne!(alone, cut, "a section was added");
        let sk = item_key(&Item::View(section.clone()), &d, &g);
        // Moved along the plane's normal: the cutting line moves.
        let mut moved = section.clone();
        let mut sec = moved.section().unwrap();
        sec.offset = 3.0;
        moved.set_section(&sec);
        *d.pages[0].items.last_mut().unwrap() = Item::View(moved);
        assert_ne!(item_key(&p, &d, &g), cut, "the plane was moved");
        // Recoloured: the parent draws the mark, so its picture changes.
        let mut red = section.clone();
        let mut sec = red.section().unwrap();
        sec.color = Some(kdraft_doc::style::Rgba::rgb(0xC6, 0x28, 0x28));
        red.set_section(&sec);
        *d.pages[0].items.last_mut().unwrap() = Item::View(red);
        assert_ne!(item_key(&p, &d, &g), cut, "the mark was recoloured");
        // The document's default colour too (it is part of the styles).
        *d.pages[0].items.last_mut().unwrap() = Item::View(section.clone());
        assert_eq!(item_key(&p, &d, &g), cut);
        d.styles.section_color = kdraft_doc::style::Rgba::rgb(0x2E, 0x7D, 0x32);
        assert_ne!(item_key(&p, &d, &g), cut, "the document colour changed");
        d.styles.section_color = kdraft_doc::style::Rgba::BLACK;
        // The section view moved on the sheet or restyled: not the parent's business.
        let mut placed = section.clone();
        placed.at.x += 30.0;
        placed.frame = !placed.frame;
        *d.pages[0].items.last_mut().unwrap() = Item::View(placed);
        assert_eq!(item_key(&p, &d, &g), cut);
        // The parent turned: the section is cut along another plane.
        let mut turned = parent.clone();
        turned.set_model_view(&ModelView {
            model: "m1".into(),
            orientation: "top".into(),
            ..Default::default()
        });
        *d.pages[0].items.last_mut().unwrap() = Item::View(section.clone());
        let n = d.pages[0].items.len();
        d.pages[0].items[n - 2] = Item::View(turned);
        assert_ne!(item_key(&Item::View(section), &d, &g), sk);
        // Deleted: the parent is as before.
        d.pages[0].items[n - 2] = p.clone();
        d.pages[0].items.pop();
        assert_eq!(item_key(&p, &d, &g), alone, "the section was deleted");
    }

    #[test]
    fn raster_jobs_produce_images() {
        let mut s = session();
        let (inputs, _) = RenderInputs::from_session(&mut s, None).unwrap();
        let inputs = Arc::new(inputs);
        let item = s.doc().pages[0].items[0].clone();
        let out = run_raster(RasterJob {
            rev: 0,
            inputs: Arc::clone(&inputs),
            what: RasterWhat::Item {
                item: Box::new(item.clone()),
            },
            key: [0; 32],
            bucket: camera::zoom_bucket(2.0),
            pixels_per_point: 1.0,
            thumb_width: 0.0,
            max_side: 4096.0,
        });
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.rgba.len(), out.size[0] * out.size[1] * 4);
        assert!(out.size[0] > 100);
        assert_eq!(out.at, item.position());
        // The image covers the view's frame.
        let frame = s.item_bounds(&item).unwrap();
        assert!(out.region.min.x <= frame.min.x && out.region.max.x >= frame.max.x);
        let page = inputs.doc.pages[2].id.clone();
        let t = run_raster(RasterJob {
            rev: 0,
            inputs,
            what: RasterWhat::Thumb { page },
            key: [0; 32],
            bucket: 0,
            pixels_per_point: 1.0,
            thumb_width: 160.0,
            max_side: 4096.0,
        });
        assert_eq!(t.size[0], 160);
        assert_eq!(t.size[1], 114);
    }

    /// A job whose slot was cancelled comes back marked `cancelled`, so the
    /// editor drops it without a word, and the thread's cancel flag is
    /// the one the STEP kernel asks (`models::step()` carries it).
    #[test]
    fn a_cancelled_raster_job_is_dropped() {
        let mut s = session();
        let (inputs, _) = RenderInputs::from_session(&mut s, None).unwrap();
        let inputs = Arc::new(inputs);
        let item = s.doc().pages[0].items[0].clone();
        let job = |inputs: Arc<RenderInputs>| RasterJob {
            rev: 0,
            inputs,
            what: RasterWhat::Item {
                item: Box::new(item.clone()),
            },
            key: [0; 32],
            bucket: camera::zoom_bucket(2.0),
            pixels_per_point: 1.0,
            thumb_width: 0.0,
            max_side: 4096.0,
        };
        let flag = crate::worker::Cancel::default();
        let out = run_raster_with(job(Arc::clone(&inputs)), Some(&flag));
        assert!(!out.cancelled, "nothing was cancelled");
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
        let out = run_raster_with(job(inputs), Some(&flag));
        assert!(out.cancelled, "a cancelled job should be dropped");
        // The flag reaches the STEP side for the length of the job and
        // no longer.
        assert!(!kdraft_engine::models::cancelled());
        kdraft_engine::models::with_cancel(Arc::clone(&flag), || {
            assert!(kdraft_engine::models::cancelled());
            assert!(kdraft_engine::models::step().cancelled());
        });
        assert!(!kdraft_engine::models::cancelled());
    }
}

#[cfg(test)]
mod samples {
    use super::*;

    /// Writes the pages-panel thumbnails of a board's default document as
    /// PNG into `KDRAFT_SAMPLES_DIR` (manual: `cargo test -p kdraft-ui
    /// write_sample_thumbnails -- --ignored`).
    #[test]
    #[ignore]
    fn write_sample_thumbnails() {
        let Some(dir) = std::env::var_os("KDRAFT_SAMPLES_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        let board = std::env::var_os("KDRAFT_SAMPLE_BOARD")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/kicad9-minimal.kicad_pcb")
            });
        let stem = board.file_stem().unwrap().to_string_lossy().into_owned();
        let mut s = Session::new_for_board(&board, None).unwrap();
        let (inputs, _) = RenderInputs::from_session(&mut s, None).unwrap();
        let inputs = Arc::new(inputs);
        for page in 0..s.doc().pages.len() {
            let out = run_raster(RasterJob {
                rev: 0,
                inputs: Arc::clone(&inputs),
                what: RasterWhat::Thumb {
                    page: s.doc().pages[page].id.clone(),
                },
                key: [0; 32],
                bucket: 0,
                pixels_per_point: 1.0,
                thumb_width: crate::app::THUMB_WIDTH,
                max_side: 4096.0,
            });
            let size = tiny_skia_size(out.size);
            let pix = kdraft_render_pixmap(out.rgba, size);
            std::fs::write(dir.join(format!("{stem}-thumb-p{}.png", page + 1)), pix).unwrap();
        }
    }

    fn tiny_skia_size(s: [usize; 2]) -> (u32, u32) {
        (s[0] as u32, s[1] as u32)
    }

    fn kdraft_render_pixmap(rgba: Vec<u8>, (w, h): (u32, u32)) -> Vec<u8> {
        kdraft_render::raster::encode_png_rgba(rgba, w, h).unwrap()
    }
}

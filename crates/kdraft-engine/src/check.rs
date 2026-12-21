//! Drawing checks (`kdraft check`, command `document.check`).
//!
//! Findings are ordered by page, then item order on the page, then check
//! kind, so the output is stable. Severities: errors make a drawing wrong
//! (broken anchors, unplaced designators, tables overflowing the drawing
//! area), warnings make it doubtful (stale board, items outside the drawing
//! area or overlapping, small text), info lines carry metrics.

use serde::Serialize;

use kdraft_board::geom::BBox;
use kdraft_doc::{Item, ViewKind};
use kdraft_layout::grid::overlaps;
use kdraft_render::dl;

use crate::bounds::board_box;
use crate::pipeline::RenderInputs;
use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    /// Short stable code, e.g. `broken-anchor`.
    pub code: &'static str,
    /// 1-based page number (0: document level).
    pub page: usize,
    pub item: Option<String>,
    pub message: String,
}

/// Smallest text height on paper that passes, mm.
pub const MIN_TEXT_HEIGHT: f64 = 0.8;
/// Allowed excess over the drawing area, mm (stroke widths).
const AREA_TOLERANCE: f64 = 0.3;
/// Overlap below this area (mm²) is ignored (touching boxes).
const OVERLAP_EPS: f64 = 0.5;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn worst(&self) -> Option<Severity> {
        self.findings
            .iter()
            .map(|f| f.severity)
            .filter(|s| *s != Severity::Info)
            .max()
    }

    /// 0 clean, 1 warnings, 2 errors.
    pub fn exit_code(&self) -> i32 {
        match self.worst() {
            Some(Severity::Error) => 2,
            Some(Severity::Warning) => 1,
            _ => 0,
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        for f in &self.findings {
            let sev = match f.severity {
                Severity::Info => "info",
                Severity::Warning => "warning",
                Severity::Error => "error",
            };
            let loc = match (f.page, &f.item) {
                (0, _) => "document".to_string(),
                (p, Some(i)) => format!("page {p}, item {i}"),
                (p, None) => format!("page {p}"),
            };
            s.push_str(&format!("{sev} [{}] {loc}: {}\n", f.code, f.message));
        }
        let n = |sv| self.findings.iter().filter(|f| f.severity == sv).count();
        s.push_str(&format!(
            "{} error(s), {} warning(s)\n",
            n(Severity::Error),
            n(Severity::Warning)
        ));
        s
    }
}

fn shrink(b: &BBox, d: f64) -> BBox {
    BBox {
        min: kdraft_board::geom::Point::new(b.min.x + d, b.min.y + d),
        max: kdraft_board::geom::Point::new(b.max.x - d, b.max.y - d),
    }
}

fn overlap_area(a: &BBox, b: &BBox) -> f64 {
    let w = a.max.x.min(b.max.x) - a.min.x.max(b.min.x);
    let h = a.max.y.min(b.max.y) - a.min.y.max(b.min.y);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

/// BOM rows that no BOM table shows; BOM items without a callout when
/// callouts to BOM items exist.
fn bom_checks(
    doc: &kdraft_doc::Document,
    board: &kdraft_board::Board,
    ctx: &kdraft_render::SheetContext,
    out: &mut Vec<Finding>,
) {
    let tables: Vec<(usize, &kdraft_doc::Table)> = doc
        .pages
        .iter()
        .enumerate()
        .flat_map(|(pi, p)| {
            p.items.iter().filter_map(move |i| match i {
                Item::Table(t) if t.kind == kdraft_doc::TableKind::Bom => Some((pi, t)),
                _ => None,
            })
        })
        .collect();
    let bom = kdraft_render::page::bom_for(doc, board, ctx);
    // What the BOM had to decide: a built-in column filled from a field,
    // one that stayed empty, a grouping field the board does not have.
    for n in &bom.notes {
        out.push(Finding {
            severity: Severity::Warning,
            code: "bom-field",
            page: tables.first().map_or(0, |(pi, _)| pi + 1),
            item: tables.first().map(|(_, t)| t.id.to_string()),
            message: format!("BOM: {n} (the Table section of the inspector can change it)"),
        });
    }
    // Grouping keys that a table's filter added to the document's own
    // grouping: said here too, so it is in the printed report.
    for (k, id) in kdraft_doc::bom_filter_group_keys(doc) {
        out.push(Finding {
            severity: Severity::Info,
            code: "bom-grouping",
            page: 0,
            item: Some(id.clone()),
            message: format!(
                "the BOM is grouped by {k} as well, because the filter of table {id} tests it"
            ),
        });
    }
    if !tables.is_empty() {
        let n = bom.lines.len();
        let mut shown = vec![false; n];
        for (_, t) in &tables {
            // Row chunks count rows of what this table's filter lets
            // through, not of the whole BOM.
            let rows =
                kdraft_render::table::bom_rows(&bom, kdraft_render::table::bom_filter_of(t, doc));
            let (a, k) = t.rows.unwrap_or((0, rows.len()));
            for i in rows
                .iter()
                .take(a.saturating_add(k).min(rows.len()))
                .skip(a)
            {
                shown[*i] = true;
            }
        }
        let missing: Vec<usize> = (0..n).filter(|i| !shown[*i]).collect();
        // A line no table lets through is filtered out, not overflowing.
        let filtered: Vec<usize> = missing
            .iter()
            .copied()
            .filter(|i| {
                tables.iter().all(|(_, t)| {
                    let f = kdraft_render::table::bom_filter_of(t, doc);
                    !f.is_empty()
                        && !kdraft_board::bom::passes(
                            &bom.lines[*i],
                            &kdraft_board::bom::parse_filter(f),
                        )
                })
            })
            .collect();
        let over: Vec<usize> = missing
            .iter()
            .copied()
            .filter(|i| !filtered.contains(i))
            .collect();
        let first_refs = |v: &[usize]| -> String {
            v.iter()
                .take(8)
                .map(|&i| bom.lines[i].refs.first().cloned().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if !over.is_empty() {
            out.push(Finding {
                severity: Severity::Error,
                code: "bom-overflow",
                page: tables[tables.len() - 1].0 + 1,
                item: Some(tables[tables.len() - 1].1.id.to_string()),
                message: format!(
                    "{} BOM line(s) not shown in any BOM table (first: {}); split the last one with `table.split` (Split across pages, in the Table section)",
                    over.len(),
                    first_refs(&over)
                ),
            });
        }
        if !filtered.is_empty() {
            let qty: usize = filtered.iter().map(|i| bom.lines[*i].qty).sum();
            out.push(Finding {
                severity: Severity::Warning,
                code: "bom-filtered-out",
                page: tables[0].0 + 1,
                item: Some(tables[0].1.id.to_string()),
                message: format!(
                    "{} BOM line(s), {qty} part(s), are left out by the filters of every BOM table (first: {}); nothing on the drawing shows them",
                    filtered.len(),
                    first_refs(&filtered)
                ),
            });
        }
        // A BOM callout pointing at a line no table shows.
        let hidden_keys: Vec<String> = missing.iter().map(|i| bom.lines[*i].key()).collect();
        for (pi, p) in doc.pages.iter().enumerate() {
            for it in &p.items {
                let Item::Callout(c) = it else { continue };
                let Some(t) = c.target.as_deref().and_then(|t| t.strip_prefix("bom:")) else {
                    continue;
                };
                if hidden_keys.iter().any(|k| k == t) {
                    out.push(Finding {
                        severity: Severity::Warning,
                        code: "bom-callout-hidden",
                        page: pi + 1,
                        item: Some(c.id.to_string()),
                        message:
                            "this callout points at a BOM line that no BOM table shows, so its number is on the drawing but not in any table"
                                .to_string(),
                    });
                }
            }
        }
    }
    // Linked views (layer pages) drawing the same layer in different
    // colours.
    {
        let ix = kdraft_doc::link::index(doc);
        let mut roots: Vec<kdraft_doc::Id> = Vec::new();
        for p in &doc.pages {
            for it in &p.items {
                if let (Item::View(_), Some(l)) = (it, it.link()) {
                    if !roots.contains(&l.to) {
                        roots.push(l.to.clone());
                    }
                }
            }
        }
        for r in roots {
            let Some(Item::View(rv)) = kdraft_doc::link::get(doc, &ix, &r) else {
                continue;
            };
            let members: Vec<&kdraft_doc::View> = std::iter::once(rv)
                .chain(kdraft_doc::link::followers(doc, &r).iter().filter_map(|f| {
                    match kdraft_doc::link::get(doc, &ix, f) {
                        Some(Item::View(v)) => Some(v),
                        _ => None,
                    }
                }))
                .collect();
            let mut layers: Vec<String> = Vec::new();
            for l in members.iter().flat_map(|v| v.layers.iter()) {
                let cols: Vec<_> = members
                    .iter()
                    .filter(|v| v.layers.contains(l))
                    .map(|v| v.layer_color(&doc.styles, l))
                    .collect();
                if cols.len() > 1 && cols.iter().any(|c| *c != cols[0]) && !layers.contains(l) {
                    layers.push(l.clone());
                }
            }
            if !layers.is_empty() {
                let page = ix.get(&r).map_or(0, |(p, _)| p + 1);
                out.push(Finding {
                    severity: Severity::Info,
                    code: "link-colours",
                    page,
                    item: Some(r.to_string()),
                    message: format!(
                        "linked views draw {} in different colours (Arrange > Match layer colours to reference)",
                        layers.join(", ")
                    ),
                });
            }
        }
    }
    // Gaps in callout label sequences, only when asked for.
    if doc.styles.strict_callout_numbering {
        let ranges: Vec<usize> = if doc.styles.callouts_per_document {
            vec![0]
        } else {
            (0..doc.pages.len()).collect()
        };
        for pi in ranges {
            let labels = kdraft_doc::callout::scope_labels(doc, pi);
            let gaps = kdraft_doc::callout::gaps(&labels);
            if !gaps.is_empty() {
                let list: Vec<String> = gaps.iter().take(8).map(u64::to_string).collect();
                out.push(Finding {
                    severity: Severity::Info,
                    code: "callout-gap",
                    page: if doc.styles.callouts_per_document {
                        0
                    } else {
                        pi + 1
                    },
                    item: None,
                    message: format!(
                        "callout numbers missing: {}{}",
                        list.join(", "),
                        if gaps.len() > 8 { ", ..." } else { "" }
                    ),
                });
            }
        }
    }
    let targets: Vec<&str> = doc
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|i| match i {
            Item::Callout(c) => c.target.as_deref().and_then(|t| t.strip_prefix("bom:")),
            _ => None,
        })
        .collect();
    if !targets.is_empty() {
        for l in &bom.lines {
            if !targets.contains(&l.key().as_str()) {
                out.push(Finding {
                    severity: Severity::Warning,
                    code: "bom-callout",
                    page: 0,
                    item: None,
                    message: format!(
                        "BOM item {} ({}) has no callout",
                        l.refs.first().cloned().unwrap_or_default(),
                        l.value
                    ),
                });
            }
        }
    }
}

/// `e` reaches outside the drawing area `area` (and is not inside the
/// notes strip left of the title block), beyond a small tolerance for
/// stroke widths. The GUI marks such items with the same rule.
pub fn extends_outside(e: &BBox, area: &BBox, strip: Option<&BBox>) -> bool {
    let t = AREA_TOLERANCE;
    let within = |a: &BBox| {
        e.min.x >= a.min.x - t
            && e.min.y >= a.min.y - t
            && e.max.x <= a.max.x + t
            && e.max.y <= a.max.y + t
    };
    let strip = strip.map(|b| BBox {
        min: kdraft_board::geom::Point::new(b.min.x - 1.0, b.min.y - 1.0),
        max: kdraft_board::geom::Point::new(b.max.x + 1.0, b.max.y + 1.0),
    });
    !(within(area) || strip.as_ref().is_some_and(within))
}

/// Runs all checks on a session (native rendering; no kicad-cli).
/// Net groups that match no net, nets in more than one group, and
/// classes the project does not define (any more).
pub fn net_group_findings(s: &Session) -> Vec<Finding> {
    let groups = s.doc().net_groups();
    if groups.is_empty() {
        return Vec::new();
    }
    let a = s.net_assignment();
    let has_project = s.net_classes().known.is_some();
    let mut out = Vec::new();
    for g in &a.empty {
        out.push(Finding {
            severity: Severity::Warning,
            code: "net-group-empty",
            page: 0,
            item: None,
            message: format!("net group \"{g}\" matches no net of the board"),
        });
    }
    for (net, gs) in &a.conflicts {
        out.push(Finding {
            severity: Severity::Warning,
            code: "net-group-overlap",
            page: 0,
            item: None,
            message: format!(
                "net {net} is in groups {}; it is drawn as \"{}\" (the first in the list)",
                gs.join(", "),
                gs[0]
            ),
        });
    }
    for (g, c) in &a.missing_classes {
        out.push(Finding {
            severity: Severity::Warning,
            code: "net-group-class",
            page: 0,
            item: None,
            message: if !s.capabilities().project {
                format!("net group \"{g}\" refers to net class \"{c}\"; ODB++ jobs carry no net classes")
            } else if has_project {
                format!("net group \"{g}\" refers to net class \"{c}\", which the project does not define")
            } else {
                format!("net group \"{g}\" refers to net class \"{c}\", but there is no project file to read classes from")
            },
        });
    }
    out
}

/// Section views: a parent that is gone, cuts that failed (parts drawn
/// uncut), sections that could not be drawn.
fn section_findings(s: &Session) -> Vec<Finding> {
    let mut out = Vec::new();
    for (pi, page) in s.doc().pages.iter().enumerate() {
        for v in page.views() {
            let Some(sec) = v.section() else { continue };
            let item = Some(v.id.0.clone());
            let Some(r) = s.models.section_of(v) else {
                out.push(Finding {
                    severity: Severity::Error,
                    code: "section-parent",
                    page: pi + 1,
                    item,
                    message: format!(
                        "section {}: its parent model view is missing or not drawn",
                        sec.letter
                    ),
                });
                continue;
            };
            let Some((l, _, nodes)) = s.models.view_of(v) else {
                continue;
            };
            match crate::models::section_result(&l, &nodes, &r) {
                Ok(res) => {
                    for p in &res.failed {
                        let name = l
                            .model
                            .nodes
                            .iter()
                            .position(|n| n.part == Some(*p))
                            .map(|n| l.model.path(n))
                            .unwrap_or_else(|| format!("part {p}"));
                        out.push(Finding {
                            severity: Severity::Warning,
                            code: "section-cut-failed",
                            page: pi + 1,
                            item: item.clone(),
                            message: format!(
                                "section {}: {name} could not be cut and is drawn uncut",
                                sec.letter
                            ),
                        });
                    }
                }
                Err(e) => out.push(Finding {
                    severity: Severity::Warning,
                    code: "section-not-drawn",
                    page: pi + 1,
                    item,
                    message: format!("section {}: {e}", sec.letter),
                }),
            }
        }
    }
    out
}

/// Pictures whose file is missing or cannot be read.
fn image_findings(s: &Session) -> Vec<Finding> {
    let mut out = Vec::new();
    for (pi, page) in s.doc().pages.iter().enumerate() {
        for it in &page.items {
            let kdraft_doc::Item::Graphic(g) = it else {
                continue;
            };
            let kdraft_doc::GraphicShape::Image { path, .. } = &g.shape else {
                continue;
            };
            if let Err(e) = s.pictures.get(path) {
                out.push(Finding {
                    severity: Severity::Error,
                    code: "image-file",
                    page: pi + 1,
                    item: Some(g.id.0.clone()),
                    message: format!("image {path}: {e}"),
                });
            }
        }
    }
    out
}

pub fn check(s: &mut Session) -> Report {
    let mut out = section_findings(s);
    out.extend(image_findings(s));
    let Some(board) = s.board_arc() else {
        // A document without a board source (models only, or drawings
        // alone) has no board to check against: that is not a fault.
        if !s.doc().has_board() {
            return Report { findings: out };
        }
        out.push(Finding {
            severity: Severity::Error,
            code: "no-board",
            page: 0,
            item: None,
            message: s
                .board_state()
                .error
                .clone()
                .unwrap_or_else(|| "no board loaded".into()),
        });
        return Report { findings: out };
    };
    out.extend(net_group_findings(s));
    // An ODB++ job whose step profile was not the board: the outline the
    // drawing is built on came from somewhere else.
    if let Some(o) = board
        .origin
        .as_ref()
        .filter(|o| !o.outline_source.is_profile())
    {
        out.push(Finding {
            severity: Severity::Warning,
            code: "odb-outline",
            page: 0,
            item: None,
            message: format!(
                "the step profile of this ODB++ job does not hold the board, so the outline was taken from {} (the Document section of the inspector can choose another)",
                o.outline_source.as_text()
            ),
        });
    }
    if let Some(h) = &s.doc().source.board_hash {
        if *h != board.hash.to_hex() {
            out.push(Finding {
                severity: Severity::Warning,
                code: "stale",
                page: 0,
                item: None,
                message: "the board changed since the document was last saved".into(),
            });
        }
    }
    let Ok((inputs, _)) = RenderInputs::from_session(s, None) else {
        return Report { findings: out };
    };
    let doc = inputs.doc.clone();
    let bb = board_box(Some(&board));
    // Placement links whose reference is gone (hand-edited files).
    let ix = kdraft_doc::link::index(&doc);
    for (pi, page) in doc.pages.iter().enumerate() {
        for it in &page.items {
            if let (Some(id), Some(l)) = (it.id(), it.link()) {
                if !ix.contains_key(&l.to) {
                    out.push(Finding {
                        severity: Severity::Error,
                        code: "link-broken",
                        page: pi + 1,
                        item: Some(id.to_string()),
                        message: format!("placement link to {} which does not exist", l.to),
                    });
                } else if kdraft_doc::link::get(&doc, &ix, &l.to)
                    .is_some_and(|r| r.link().is_some())
                {
                    out.push(Finding {
                        severity: Severity::Warning,
                        code: "link-chain",
                        page: pi + 1,
                        item: Some(id.to_string()),
                        message: format!("placement link to {}, which is itself linked", l.to),
                    });
                }
            }
        }
    }
    for (pi, page) in doc.pages.iter().enumerate() {
        let pn = pi + 1;
        let area = s.drawing_area(pi);
        // The strip left of the title block also takes notes.
        let strip = {
            let (sheet, _, _) = s.sheet_for_page(pi);
            kdraft_doc::notes_strip(&sheet, &page.size, 0.0)
        };
        let mut boxes: Vec<(String, BBox, &Item)> = Vec::new();
        for it in &page.items {
            let Some(id) = it.id().map(|i| i.to_string()) else {
                continue;
            };
            let (items, warnings) = inputs.render_item(it);
            for w in warnings {
                let (sev, code) = if w.contains("broken anchor") {
                    (Severity::Error, "broken-anchor")
                } else if w.contains("unplaced") {
                    (Severity::Error, "unplaced-designator")
                } else if w.contains("not rendered") {
                    (Severity::Info, "not-rendered")
                } else if w.contains("unknown variable") {
                    (Severity::Warning, "unknown-variable")
                } else if w.contains("overflow") {
                    (Severity::Error, "table-overflow")
                } else {
                    (Severity::Warning, "render")
                };
                out.push(Finding {
                    severity: sev,
                    code,
                    page: pn,
                    item: Some(id.clone()),
                    message: w,
                });
            }
            for t in dl::texts(&items) {
                if !t.invisible && t.size < MIN_TEXT_HEIGHT - 1e-9 {
                    out.push(Finding {
                        severity: Severity::Warning,
                        code: "small-text",
                        page: pn,
                        item: Some(id.clone()),
                        message: format!("text {:?} is {:.2} mm high", t.text, t.size),
                    });
                    break;
                }
            }
            if let Item::View(v) = it {
                if v.kind == ViewKind::Assembly && !v.wants_plot() {
                    let map = kdraft_render::view::ViewMap::new(v, bb);
                    let side = match v.side {
                        kdraft_doc::ViewSide::Front => kdraft_board::Side::Front,
                        kdraft_doc::ViewSide::Back => kdraft_board::Side::Back,
                    };
                    let l = kdraft_render::assembly::render(
                        &board,
                        &map,
                        side,
                        &v.assembly,
                        &inputs.fonts,
                    );
                    let st = &l.stats;
                    out.push(Finding {
                        severity: Severity::Info,
                        code: "designators",
                        page: pn,
                        item: Some(id.clone()),
                        message: format!(
                            "{} designators: {} inside, {} outside, {} with leader, {} over other parts, {} unplaced",
                            l.labels.len(),
                            st.inside,
                            st.outside,
                            st.leader,
                            st.over_bodies,
                            st.unplaced
                        ),
                    });
                }
            }
            // The extent used for area and overlap checks: views by their
            // outline box (their texts may legitimately reach further),
            // everything else by what is drawn.
            let extent = match it {
                Item::View(v) if v.kind == kdraft_doc::ViewKind::Render3d => {
                    Some(crate::bounds::render3d_bounds(v, bb, Some(&inputs.renders)))
                }
                Item::View(v) => Some(kdraft_doc::ops::view_bounds(v, bb)),
                _ => dl::items_bbox(&items, &inputs.fonts),
            };
            let Some(e) = extent else { continue };
            if let Some(a) = area {
                let inside = !extends_outside(&e, &a, strip.as_ref());
                if !inside {
                    let linked = it.link().is_some();
                    let (sev, code) = if matches!(it, Item::Table(_)) {
                        (Severity::Error, "table-overflow")
                    } else if linked {
                        (Severity::Warning, "link-outside-area")
                    } else {
                        (Severity::Warning, "outside-area")
                    };
                    let split =
                        matches!(it, Item::Table(t) if t.kind == kdraft_doc::TableKind::Bom);
                    out.push(Finding {
                        severity: sev,
                        code,
                        page: pn,
                        item: Some(id.clone()),
                        message: format!(
                            "{}extends outside the drawing area ({:.1}..{:.1} x {:.1}..{:.1} mm vs {:.1}..{:.1} x {:.1}..{:.1} mm){}",
                            if linked {
                                "linked placement: this page's drawing area cannot hold it; "
                            } else {
                                ""
                            },
                            e.min.x, e.max.x, e.min.y, e.max.y, a.min.x, a.max.x, a.min.y, a.max.y,
                            if split {
                                "; split it with `table.split` (Split across pages, in the Table section)"
                            } else {
                                ""
                            }
                        ),
                    });
                }
            }
            // A name that was moved out of the drawing area: the view's
            // own box does not cover it, so it is checked on its own.
            if let (Item::View(v), Some(a)) = (it, area) {
                if v.label.moved() {
                    let ctx = crate::bounds::BoundsCtx {
                        bom: None,
                        effective_bom: None,
                        net_classes: None,
                        doc: Some(&inputs.doc),
                        board: Some(&board),
                        fonts: &inputs.fonts,
                        styles: &inputs.doc.styles,
                        mode: crate::bounds::BoundsMode::Frame,
                        renders: Some(&inputs.renders),
                    };
                    if let Some(l) = crate::bounds::view_label(v, &ctx) {
                        if extends_outside(&l.bbox, &a, strip.as_ref()) {
                            out.push(Finding {
                                severity: Severity::Warning,
                                code: "view-name-outside",
                                page: pn,
                                item: Some(id.clone()),
                                message: format!(
                                    "the view's name was moved outside the drawing area ({:.1}, {:.1} mm)",
                                    l.at.x, l.at.y
                                ),
                            });
                        }
                    }
                }
            }
            boxes.push((id, e, it));
        }
        // Overlaps, except a dimension or callout with its own view.
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (ia, ba, a) = &boxes[i];
                let (ib, bbx, b) = &boxes[j];
                let tied = |x: &Item, y: &Item| match (x, y) {
                    (Item::Dimension(d), Item::View(v)) => d.view.as_ref() == Some(&v.id),
                    (Item::Callout(c), Item::View(v)) => c.view.as_ref() == Some(&v.id),
                    // Dimensions of one view cross each other's extension
                    // lines by design.
                    (Item::Dimension(d), Item::Dimension(e)) => {
                        d.view.is_some() && d.view == e.view
                    }
                    _ => false,
                };
                if tied(a, b) || tied(b, a) {
                    continue;
                }
                if overlaps(&shrink(ba, 0.01), &shrink(bbx, 0.01))
                    && overlap_area(ba, bbx) > OVERLAP_EPS
                {
                    out.push(Finding {
                        severity: Severity::Warning,
                        code: "overlap",
                        page: pn,
                        item: Some(ia.clone()),
                        message: format!("overlaps item {ib}"),
                    });
                }
            }
        }
    }
    bom_checks(&doc, &board, &inputs.ctx, &mut out);
    // Stable: page, then the order produced above (item order); within an
    // item the checks run in a fixed order.
    out.sort_by_key(|f| f.page);
    Report { findings: out }
}

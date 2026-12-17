//! Simple tables: column widths from measured content, header row, borders;
//! and the drill and layer stack tables generated from the board model.

use kdraft_board::geom::{BBox, Point};
use kdraft_board::{Board, DrillShape, HoleKind};
use kdraft_doc::table_row_height;

use crate::dl::{Color, HAlign, Item, Path, Stroke, TextRun, VAlign};
use crate::font::Fonts;

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// Key used by document column selections.
    pub key: String,
    pub title: String,
    pub align: HAlign,
    /// Cells hold drill-symbol row indices: drawn as the symbol (with the
    /// letter kept as invisible, searchable text).
    pub symbols: bool,
    /// Cells hold `#RRGGBB` colours: drawn as a filled swatch.
    pub swatch: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableData {
    pub title: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
    /// Bold last row (totals).
    pub footer: Option<Vec<String>>,
}

impl TableData {
    /// Keeps only the columns named in `cols`, in that order and under
    /// the headings they give. A column this table cannot fill is left
    /// out; `cols` empty, or naming none of them, keeps all columns.
    pub fn select_cols(&self, cols: &[kdraft_doc::TableColumn]) -> TableData {
        let keys: Vec<String> = cols.iter().map(|c| c.key.clone()).collect();
        let mut out = self.select(&keys);
        for col in &mut out.columns {
            if let Some(t) = cols
                .iter()
                .find(|c| c.key == col.key)
                .and_then(|c| c.title.clone())
            {
                col.title = t;
            }
        }
        out
    }

    /// Keeps only the columns named in `keys`, in that order; all columns
    /// if `keys` is empty or names none of them.
    pub fn select(&self, keys: &[String]) -> TableData {
        let idx: Vec<usize> = keys
            .iter()
            .filter_map(|k| self.columns.iter().position(|c| &c.key == k))
            .collect();
        if idx.is_empty() {
            return self.clone();
        }
        let pick = |r: &Vec<String>| {
            idx.iter()
                .map(|&i| r.get(i).cloned().unwrap_or_default())
                .collect()
        };
        TableData {
            title: self.title.clone(),
            columns: idx.iter().map(|&i| self.columns[i].clone()).collect(),
            rows: self.rows.iter().map(pick).collect(),
            footer: self.footer.as_ref().map(pick),
        }
    }
}

/// Number with up to `max_dec` decimals, trailing zeros removed, but at
/// least `min_dec`.
pub fn fmt_num(v: f64, min_dec: usize, max_dec: usize) -> String {
    let mut s = format!("{v:.max_dec$}");
    if s.contains('.') {
        let dot = s.find('.').unwrap_or(s.len());
        while s.len() > dot + 1 + min_dec && s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s
}

fn col(key: &str, title: &str, align: HAlign) -> Column {
    Column {
        key: key.to_string(),
        title: title.to_string(),
        align,
        symbols: false,
        swatch: false,
    }
}

/// Symbol letters A..Z, AA.. for drill rows (placeholders for drill
/// symbols).
pub fn symbol(i: usize) -> String {
    let mut n = i;
    let mut s = Vec::new();
    loop {
        s.push((b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s.iter().rev().collect()
}

pub fn drill_table(board: &Board) -> TableData {
    let table = board.drill_table();
    let spans = table.iter().any(|r| r.span.is_some());
    let tools = table.iter().any(|r| !r.tools.is_empty());
    let rows: Vec<Vec<String>> = table
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (size, slot) = match r.shape {
                DrillShape::Round { diameter } => (fmt_num(diameter, 2, 3), false),
                DrillShape::Oval { width, height } => (
                    format!("{} x {}", fmt_num(width, 2, 3), fmt_num(height, 2, 3)),
                    true,
                ),
            };
            let kind = match (r.kind, slot) {
                (HoleKind::Via, _) => "via",
                (HoleKind::Pad, true) => "slot",
                (HoleKind::Pad, false) => "pad",
            };
            let mut row = vec![symbol(i)];
            if tools {
                let mut t = r.tools.clone();
                t.sort_unstable();
                row.push(
                    t.iter()
                        .map(|n| format!("T{n}"))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            row.extend([
                size,
                if r.plated { "PTH" } else { "NPTH" }.to_string(),
                kind.to_string(),
            ]);
            if spans {
                row.push(match &r.span {
                    Some((a, b)) => format!("{a} - {b}"),
                    None => "through".to_string(),
                });
            }
            row.push(r.count.to_string());
            row
        })
        .collect();
    let total: usize = table.iter().map(|r| r.count).sum();
    let mut columns = vec![Column {
        symbols: true,
        swatch: false,
        ..col("symbol", "SYM", HAlign::Center)
    }];
    if tools {
        columns.push(col("tool", "TOOL", HAlign::Left));
    }
    columns.extend([
        col("diameter", "SIZE (mm)", HAlign::Right),
        col("plated", "PLATING", HAlign::Center),
        col("type", "TYPE", HAlign::Left),
    ]);
    if spans {
        columns.push(col("span", "SPAN", HAlign::Left));
    }
    columns.push(col("count", "QTY", HAlign::Right));
    let mut footer = vec![String::new(); columns.len()];
    if let Some(f) = footer.get_mut(1) {
        *f = "TOTAL".to_string();
    }
    if let Some(f) = footer.last_mut() {
        *f = total.to_string();
    }
    TableData {
        title: "DRILL TABLE".to_string(),
        columns,
        rows,
        footer: Some(footer),
    }
}

/// Copper and dielectric layers: the ones a thickness must be given for.
fn structural(kind: &str) -> bool {
    kdraft_board::StackupLayer::structural(kind)
}

pub fn stackup_table(board: &Board) -> TableData {
    let columns = vec![
        col("layer", "LAYER", HAlign::Left),
        col("type", "TYPE", HAlign::Left),
        col("material", "MATERIAL", HAlign::Left),
        col("thickness", "THICKNESS (mm)", HAlign::Right),
    ];
    let Some(st) = &board.stackup else {
        let thick = board
            .thickness
            .map_or("-".to_string(), |t| fmt_num(t, 2, 4));
        return TableData {
            title: "LAYER STACK".to_string(),
            columns,
            rows: vec![vec![
                "(no stackup in board file)".to_string(),
                String::new(),
                String::new(),
                String::new(),
            ]],
            footer: Some(vec![
                "BOARD THICKNESS".to_string(),
                String::new(),
                String::new(),
                thick,
            ]),
        };
    };
    let rows = st
        .layers
        .iter()
        .map(|l| {
            vec![
                if l.sublayer > 0 {
                    format!("{} ({})", l.name, l.sublayer + 1)
                } else {
                    l.name.clone()
                },
                l.kind.clone(),
                l.material.clone().unwrap_or_default(),
                l.thickness.map_or_else(
                    || {
                        if structural(&l.kind) {
                            "not specified".to_string()
                        } else {
                            String::new()
                        }
                    },
                    |t| fmt_num(t, 3, 4),
                ),
            ]
        })
        .collect();
    let total = match st.known_thickness().or(board.thickness) {
        Some(t) => fmt_num(t, 3, 4),
        None => "not specified".to_string(),
    };
    TableData {
        title: "LAYER STACK".to_string(),
        columns,
        rows,
        footer: Some(vec![
            "TOTAL".to_string(),
            String::new(),
            st.copper_finish
                .as_ref()
                .map(|f| f.trim())
                .filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("none"))
                .map_or(String::new(), |f| format!("finish {f}")),
            total,
        ]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableStyle {
    pub text_height: f64,
    pub line_width: f64,
    /// Fill behind the column header row.
    pub header_fill: Option<Color>,
}

impl TableStyle {
    /// From an effective table style (border and text colours are applied
    /// afterwards with [`crate::graphic::Recolor`]).
    pub fn from_style(s: &kdraft_doc::style::ItemStyle) -> TableStyle {
        TableStyle {
            text_height: s.text_height.unwrap_or(2.5),
            line_width: s.width.unwrap_or(0.25),
            header_fill: s
                .header_fill
                .filter(|c| !c.is_none())
                .map(|c| crate::graphic::color(c, 1.0)),
        }
    }
}

/// Lays the table out with its top-left corner at `at`. Cells may hold
/// several lines separated by `\n`; such rows grow by
/// [`kdraft_doc::table_line_height`] per extra line. Returns the items and
/// the table's box.
pub fn layout(t: &TableData, at: Point, style: TableStyle, fonts: &Fonts) -> (Vec<Item>, BBox) {
    let th = style.text_height;
    let row_h = table_row_height(th);
    let line_h = kdraft_doc::table_line_height(th);
    let pad = 0.8 * th;
    let n = t.columns.len().max(1);
    let mut widths = vec![0.0f64; n];
    let mut all_rows: Vec<(&Vec<String>, bool)> = t.rows.iter().map(|r| (r, false)).collect();
    if let Some(f) = &t.footer {
        all_rows.push((f, true));
    }
    for (i, c) in t.columns.iter().enumerate() {
        widths[i] = fonts.width(&c.title, th, true);
    }
    for (r, bold) in &all_rows {
        for (i, cell) in r.iter().enumerate().take(n) {
            for l in cell.split('\n') {
                widths[i] = widths[i].max(fonts.width(l, th, *bold));
            }
        }
    }
    for w in &mut widths {
        *w += 2.0 * pad;
    }
    let mut total_w: f64 = widths.iter().sum();
    let title_w = fonts.width(&t.title, th, true) + 2.0 * pad;
    if title_w > total_w {
        let extra = (title_w - total_w) / n as f64;
        for w in &mut widths {
            *w += extra;
        }
        total_w = title_w;
    }
    // Row tops: title, header, then data rows of varying height.
    let lines_of = |r: &Vec<String>| r.iter().map(|c| c.split('\n').count()).max().unwrap_or(1);
    let mut tops = vec![at.y, at.y + row_h];
    let mut y = at.y + 2.0 * row_h;
    for (r, _) in &all_rows {
        tops.push(y);
        y += row_h + (lines_of(r) - 1) as f64 * line_h;
    }
    let total_h = y - at.y;
    let bbox = BBox {
        min: at,
        max: Point::new(at.x + total_w, at.y + total_h),
    };
    let mut items = Vec::new();
    if let Some(c) = style.header_fill {
        items.push(Item::filled(
            Path::rect(&BBox {
                min: Point::new(at.x, at.y + row_h),
                max: Point::new(at.x + total_w, at.y + 2.0 * row_h),
            }),
            c,
        ));
    }
    let thin = Stroke::solid(style.line_width * 0.6, Color::BLACK);
    let thick = Stroke::solid(style.line_width, Color::BLACK);
    items.push(Item::stroked(Path::rect(&bbox), thick.clone()));
    let n_rows = tops.len();
    for (k, &y) in tops.iter().enumerate().skip(1) {
        let s = if k <= 2 || (t.footer.is_some() && k == n_rows - 1) {
            thick.clone()
        } else {
            thin.clone()
        };
        items.push(Item::stroked(
            Path::line(Point::new(at.x, y), Point::new(at.x + total_w, y)),
            s,
        ));
    }
    let mut x = at.x;
    for w in &widths[..n - 1] {
        x += w;
        items.push(Item::stroked(
            Path::line(Point::new(x, at.y + row_h), Point::new(x, at.y + total_h)),
            thin.clone(),
        ));
    }
    let text = |s: &str, x: f64, y: f64, align: HAlign, bold: bool| {
        Item::Text(TextRun {
            text: s.to_string(),
            at: Point::new(x, y),
            size: th,
            h_align: align,
            v_align: VAlign::Center,
            rotation: 0.0,
            bold,
            italic: false,
            color: Color::BLACK,
            invisible: false,
        })
    };
    items.push(text(
        &t.title,
        at.x + total_w / 2.0,
        at.y + row_h / 2.0,
        HAlign::Center,
        true,
    ));
    let cell_x = |i: usize, align: HAlign| {
        let x0 = at.x + widths[..i].iter().sum::<f64>();
        match align {
            HAlign::Left => x0 + pad,
            HAlign::Center => x0 + widths[i] / 2.0,
            HAlign::Right => x0 + widths[i] - pad,
        }
    };
    let hy = at.y + 1.5 * row_h;
    for (i, c) in t.columns.iter().enumerate() {
        items.push(text(
            &c.title,
            cell_x(i, HAlign::Center),
            hy,
            HAlign::Center,
            true,
        ));
    }
    for (k, (r, bold)) in all_rows.iter().enumerate() {
        let y = tops[k + 2] + 0.5 * row_h;
        for (i, cell) in r.iter().enumerate().take(n) {
            if cell.is_empty() {
                continue;
            }
            let a = t.columns.get(i).map_or(HAlign::Left, |c| c.align);
            if t.columns.get(i).is_some_and(|c| c.swatch) {
                if let Some(rgba) = kdraft_doc::style::Rgba::parse(cell) {
                    let c = Point::new(cell_x(i, HAlign::Center), y);
                    let (w, h) = (2.4 * th, 0.9 * th);
                    let r = BBox {
                        min: Point::new(c.x - w / 2.0, c.y - h / 2.0),
                        max: Point::new(c.x + w / 2.0, c.y + h / 2.0),
                    };
                    items.push(Item::filled(
                        Path::rect(&r),
                        crate::graphic::color(rgba, 1.0),
                    ));
                    items.push(Item::stroked(Path::rect(&r), thin.clone()));
                    continue;
                }
            }
            if t.columns.get(i).is_some_and(|c| c.symbols) && !*bold {
                let c = Point::new(cell_x(i, HAlign::Center), y);
                items.extend(crate::symbols::draw(
                    &crate::symbols::symbol(k),
                    c,
                    1.3 * th,
                    0.6 * style.line_width,
                    Color::BLACK,
                ));
                if let Item::Text(mut tr) = text(cell, c.x, y, HAlign::Center, false) {
                    tr.invisible = true;
                    items.push(Item::Text(tr));
                }
                continue;
            }
            for (li, l) in cell.split('\n').enumerate() {
                items.push(text(l, cell_x(i, a), y + li as f64 * line_h, a, *bold));
            }
        }
    }
    (items, bbox)
}

/// Net names listed in a legend row when a group has at most this many.
pub const LEGEND_MAX_NAMES: usize = 6;

/// The net legend: one row per group (swatch, name, label, number of nets
/// and the nets when there are few).
pub fn net_legend_table(
    groups: &[kdraft_doc::netgroup::NetGroup],
    a: &kdraft_doc::netgroup::Assignment,
    all: &[kdraft_doc::netgroup::NetGroup],
) -> TableData {
    let mut swatch = col("swatch", "", HAlign::Center);
    swatch.swatch = true;
    let rows = groups
        .iter()
        .map(|g| {
            let members = all
                .iter()
                .position(|x| x.name == g.name)
                .and_then(|i| a.members.get(i))
                .cloned()
                .unwrap_or_default();
            let names = if members.is_empty() {
                "-".to_string()
            } else if members.len() <= LEGEND_MAX_NAMES {
                members.join(", ")
            } else {
                format!("{}, ...", members[..LEGEND_MAX_NAMES - 1].join(", "))
            };
            vec![
                g.color.to_string(),
                g.name.clone(),
                g.label.clone().unwrap_or_default(),
                members.len().to_string(),
                names,
            ]
        })
        .collect();
    TableData {
        title: "NET GROUPS".to_string(),
        columns: vec![
            swatch,
            col("group", "GROUP", HAlign::Left),
            col("label", "DESCRIPTION", HAlign::Left),
            col("count", "NETS", HAlign::Right),
            col("nets", "NET NAMES", HAlign::Left),
        ],
        rows,
        footer: None,
    }
}

/// Columns of a BOM table that chooses none, and whose document chooses
/// none either: kdraft's starting set, which the user can change and
/// save as a template. Part fields are offered as `field:<label>`.
pub const BOM_DEFAULT_COLUMNS: [&str; 5] = ["item", "qty", "refs", "value", "footprint"];

/// Built-in BOM columns, in the order they are offered.
pub const BOM_BUILTIN_COLUMNS: [&str; 8] = [
    "item",
    "qty",
    "refs",
    "value",
    "footprint",
    "dnp",
    "mount",
    "side",
];

/// The label under a BOM table's total.
pub const TOTAL_LABEL: &str = "TOTAL";

/// The default columns for `bom`: [`BOM_DEFAULT_COLUMNS`], plus a DNP
/// column when any line is not populated.
pub fn bom_default_columns(bom: &kdraft_board::bom::Bom) -> Vec<kdraft_doc::TableColumn> {
    let mut v: Vec<kdraft_doc::TableColumn> = BOM_DEFAULT_COLUMNS
        .iter()
        .map(|k| kdraft_doc::TableColumn::new(*k))
        .collect();
    if bom.lines.iter().any(|l| l.dnp) {
        v.push(kdraft_doc::TableColumn::new("dnp"));
    }
    v
}

/// Every column a BOM table can show, in the order they are offered:
/// the built-ins, then one `field:<label>` per part field.
pub fn bom_columns(bom: &kdraft_board::bom::Bom) -> Vec<String> {
    bom_columns_of_fields(&bom.fields())
}

/// [`bom_columns`] from a field list already gathered (the editor builds
/// one per frame at most).
pub fn bom_columns_of_fields(fields: &[String]) -> Vec<String> {
    let mut v: Vec<String> = BOM_BUILTIN_COLUMNS.iter().map(|s| s.to_string()).collect();
    v.extend(
        fields
            .iter()
            .map(|f| format!("{}{f}", kdraft_board::bom::FIELD_PREFIX)),
    );
    v
}

/// The columns a BOM table shows: its own, else the document's, else
/// kdraft's starting set.
pub fn bom_columns_of<'a>(
    t: &'a kdraft_doc::Table,
    doc: &'a kdraft_doc::Document,
    bom: &kdraft_board::bom::Bom,
) -> std::borrow::Cow<'a, [kdraft_doc::TableColumn]> {
    use std::borrow::Cow;
    if !t.columns.is_empty() {
        Cow::Borrowed(&t.columns)
    } else if !doc.bom.columns.is_empty() {
        Cow::Borrowed(&doc.bom.columns)
    } else {
        Cow::Owned(bom_default_columns(bom))
    }
}

/// The filter a BOM table applies: its own, else the document's.
pub fn bom_filter_of<'a>(t: &'a kdraft_doc::Table, doc: &'a kdraft_doc::Document) -> &'a [String] {
    if t.filter.is_empty() {
        &doc.bom.filter
    } else {
        &t.filter
    }
}

/// The lines a filter lets through, as indices into `bom.lines`.
pub fn bom_rows(bom: &kdraft_board::bom::Bom, filter: &[String]) -> Vec<usize> {
    let conds = kdraft_board::bom::parse_filter(filter);
    (0..bom.lines.len())
        .filter(|i| kdraft_board::bom::passes(&bom.lines[*i], &conds))
        .collect()
}

/// A BOM table ready to draw: the lines `filter` lets through, the chunk
/// `rows` names of those, under `cols`. `numbers` are the item numbers of
/// the whole BOM, so a part keeps its number in every table.
pub fn bom_table_for(
    bom: &kdraft_board::bom::Bom,
    numbers: &[usize],
    rows: Option<(usize, usize)>,
    cols: &[kdraft_doc::TableColumn],
    filter: &[String],
) -> TableData {
    let mut t = bom_table_rows(bom, numbers, rows, filter).select_cols(cols);
    if let Some(f) = t.footer.as_mut() {
        if f.iter().all(|c| !c.starts_with(TOTAL_LABEL)) {
            let qty = t.columns.iter().position(|c| c.key == "qty");
            // Beside the quantity: the first column that is not it.
            if let Some(i) = (0..t.columns.len()).find(|i| Some(*i) != qty) {
                f[i] = total_text(filter);
            }
        }
    }
    t
}

/// `TOTAL (fitted)`, or what a filtered table's total counts.
fn total_text(filter: &[String]) -> String {
    if filter.is_empty() {
        format!("{TOTAL_LABEL} (fitted)")
    } else {
        format!("{TOTAL_LABEL} (shown, fitted)")
    }
}

/// A BOM table: the lines of `bom` that `filter` lets through, chunked
/// by `rows`, numbered by `numbers` (item numbers of the whole BOM).
/// Part fields are columns `field:<label>`.
pub fn bom_table_rows(
    bom: &kdraft_board::bom::Bom,
    numbers: &[usize],
    rows: Option<(usize, usize)>,
    filter: &[String],
) -> TableData {
    use kdraft_board::bom::{wrap_refs, BomSource, REF_WRAP_CHARS};
    let shown = bom_rows(bom, filter);
    let n = shown.len();
    let (start, count) = rows.unwrap_or((0, n));
    let end = start.saturating_add(count).min(n);
    let fields = bom.fields();
    let mut columns = vec![
        col("item", "ITEM", HAlign::Right),
        col("qty", "QTY", HAlign::Right),
        col("refs", "REFERENCES", HAlign::Left),
        col("value", "VALUE", HAlign::Left),
        col("footprint", "FOOTPRINT", HAlign::Left),
        col("dnp", "DNP", HAlign::Center),
        col("mount", "MOUNT", HAlign::Left),
        col("side", "SIDE", HAlign::Left),
    ];
    for c in &fields {
        columns.push(col(
            &format!("{}{c}", kdraft_board::bom::FIELD_PREFIX),
            &c.to_uppercase(),
            HAlign::Left,
        ));
    }
    let row_of = |i: usize| {
        let l = &bom.lines[i];
        let fp = l.footprint.rsplit(':').next().unwrap_or(&l.footprint);
        let mut r = vec![
            numbers.get(i).map_or(String::new(), |n| n.to_string()),
            l.qty.to_string(),
            wrap_refs(&l.refs, REF_WRAP_CHARS).join("\n"),
            l.value.clone(),
            fp.to_string(),
            if l.dnp { "DNP".into() } else { String::new() },
            l.mount.replace("through_hole", "THT").to_uppercase(),
            l.side.to_uppercase(),
        ];
        for c in &fields {
            r.push(l.fields.get(c).cloned().unwrap_or_default());
        }
        r
    };
    let out: Vec<Vec<String>> = shown[start.min(end)..end]
        .iter()
        .map(|i| row_of(*i))
        .collect();
    let mut title = match bom.source {
        BomSource::Schematic => "BILL OF MATERIALS".to_string(),
        BomSource::Pcb => "BILL OF MATERIALS (FROM PCB)".to_string(),
    };
    // A filtered table says what it holds, continuation chunks too.
    if let Some(l) = kdraft_board::bom::filter_label(&kdraft_board::bom::parse_filter(filter)) {
        title.push_str(&format!(" - {l}"));
    }
    if start > 0 {
        title.push_str(" (CONT.)");
    }
    let total: usize = shown
        .iter()
        .map(|i| &bom.lines[*i])
        .filter(|l| !l.dnp)
        .map(|l| l.qty)
        .sum();
    let footer = (end == n).then(|| {
        let mut f = vec![String::new(); columns.len()];
        f[1] = total.to_string();
        f[2] = total_text(filter);
        f
    });
    TableData {
        title,
        columns,
        rows: out,
        footer,
    }
}

/// A BOM table of every line, as [`bom_table_rows`] without a filter.
pub fn bom_table(
    bom: &kdraft_board::bom::Bom,
    numbers: &[usize],
    rows: Option<(usize, usize)>,
) -> TableData {
    bom_table_rows(bom, numbers, rows, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        Board::load(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/kicad9-minimal.kicad_pcb"),
        )
        .unwrap()
    }

    fn bom_of() -> kdraft_board::bom::Bom {
        let b = Board::load(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/kicad9-bom.kicad_pcb"),
        )
        .unwrap();
        kdraft_board::bom::from_board(&b)
    }

    #[test]
    fn columns_are_chosen_renamed_and_reordered() {
        let bom = bom_of();
        let nums: Vec<usize> = (1..=bom.lines.len()).collect();
        let cols: Vec<kdraft_doc::TableColumn> = ["qty", "item", "field:MPN=PART NO", "value"]
            .iter()
            .map(|c| kdraft_doc::TableColumn::parse(c))
            .collect();
        let t = bom_table_for(&bom, &nums, None, &cols, &[]);
        assert_eq!(
            t.columns.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            ["qty", "item", "field:MPN", "value"]
        );
        assert_eq!(t.columns[2].title, "PART NO");
        // The total stays beside the quantity wherever that column is.
        let f = t.footer.unwrap();
        assert!(f[0].parse::<usize>().is_ok(), "{f:?}");
        assert!(f[1].starts_with("TOTAL"), "{f:?}");
        // Without a quantity column the label still has a place.
        let cols: Vec<kdraft_doc::TableColumn> = ["item", "refs", "value"]
            .iter()
            .map(|c| kdraft_doc::TableColumn::new(*c))
            .collect();
        let t = bom_table_for(&bom, &nums, None, &cols, &[]);
        let f = t.footer.unwrap();
        assert!(f.iter().any(|c| c.starts_with("TOTAL")), "{f:?}");
        // A column the board cannot fill is left out, not a crash.
        let cols = vec![kdraft_doc::TableColumn::new("field:Nope")];
        let t = bom_table_for(&bom, &nums, None, &cols, &[]);
        assert!(!t.columns.is_empty());
    }

    #[test]
    fn a_filtered_table_shows_and_says_what_it_holds() {
        let bom = bom_of();
        let nums: Vec<usize> = (1..=bom.lines.len()).collect();
        let cols = bom_default_columns(&bom);
        let smd = bom_table_for(&bom, &nums, None, &cols, &["mount=smd".to_string()]);
        let tht = bom_table_for(
            &bom,
            &nums,
            None,
            &cols,
            &["mount=through_hole".to_string()],
        );
        assert!(smd.title.ends_with("SMD"), "{}", smd.title);
        assert!(tht.title.ends_with("THROUGH HOLE"), "{}", tht.title);
        assert_eq!(smd.rows.len() + tht.rows.len(), bom.lines.len());
        // The totals count what each table shows, and say so.
        let cell = |t: &TableData, key: &str| {
            let i = t.columns.iter().position(|c| c.key == key).unwrap();
            t.footer.as_ref().unwrap()[i].clone()
        };
        let label = |t: &TableData| {
            t.footer
                .as_ref()
                .unwrap()
                .iter()
                .find(|c| c.starts_with("TOTAL"))
                .cloned()
                .unwrap_or_default()
        };
        assert!(label(&smd).contains("shown"), "{}", label(&smd));
        let qty = |t: &TableData| cell(t, "qty").parse::<usize>().unwrap_or_default();
        let all = bom_table_for(&bom, &nums, None, &cols, &[]);
        assert_eq!(qty(&smd) + qty(&tht), qty(&all));
        // The same part keeps its item number in both tables.
        let item = |t: &TableData, r: &str| {
            t.rows
                .iter()
                .find(|row| row[2].contains(r))
                .map(|row| row[0].clone())
        };
        assert_eq!(item(&smd, "R1"), item(&all, "R1"));
        assert_eq!(item(&tht, "J1"), item(&all, "J1"));
        // A continuation chunk of a filtered table says what it holds.
        let cont = bom_table_for(&bom, &nums, Some((1, 2)), &cols, &["mount=smd".to_string()]);
        assert!(
            cont.title.contains("SMD") && cont.title.contains("CONT."),
            "{}",
            cont.title
        );
    }

    #[test]
    fn dnp_in_its_own_column_value_untouched() {
        use kdraft_board::bom::{Bom, BomLine, BomSource};
        let line = |r: &str, v: &str, dnp: bool| BomLine {
            refs: vec![r.into()],
            qty: 1,
            value: v.into(),
            footprint: "Lib:FP".into(),
            dnp,
            fields: Default::default(),
            key: None,
            mount: String::new(),
            side: String::new(),
        };
        let bom = Bom {
            source: BomSource::Schematic,
            lines: vec![line("R1", "10k", false), line("J12", "ST_STDC14", true)],
            extra_columns: Vec::new(),
            notes: Vec::new(),
        };
        let cols = bom_default_columns(&bom);
        assert_eq!(cols.last().map(|c| c.key.as_str()), Some("dnp"));
        let t = bom_table_for(&bom, &[1, 2], None, &cols, &[]);
        let vi = t.columns.iter().position(|c| c.key == "value").unwrap();
        let di = t.columns.iter().position(|c| c.key == "dnp").unwrap();
        assert_eq!(t.rows[1][vi], "ST_STDC14");
        assert_eq!(t.rows[1][di], "DNP");
        assert_eq!(t.rows[0][di], "");
        let fitted = Bom {
            lines: vec![line("R1", "10k", false)],
            ..bom
        };
        assert!(!bom_default_columns(&fitted).iter().any(|c| c.key == "dnp"));
    }

    #[test]
    fn drill_and_stackup_tables() {
        let b = board();
        let d = drill_table(&b);
        assert_eq!(d.rows.len(), 4);
        assert_eq!(d.rows[0][0], "A");
        assert_eq!(d.rows[0][1], "0.30");
        assert_eq!(d.rows[0][2], "PTH");
        assert_eq!(d.rows[0][3], "via");
        assert!(d
            .rows
            .iter()
            .any(|r| r[3] == "slot" && r[1].contains(" x ")));
        assert!(d.rows.iter().any(|r| r[2] == "NPTH"));
        assert_eq!(d.footer.as_ref().unwrap()[4], "5");
        let s = stackup_table(&b);
        assert_eq!(s.rows.len(), 7);
        assert_eq!(s.footer.as_ref().unwrap()[3], "1.600");
        assert_eq!(s.footer.as_ref().unwrap()[2], "finish ENIG");
        for none in ["None", "", " none "] {
            let mut b2 = b.clone();
            if let Some(st) = b2.stackup.as_mut() {
                st.copper_finish = Some(none.to_string());
            }
            assert_eq!(stackup_table(&b2).footer.unwrap()[2], "", "{none:?}");
        }
        let sel = d.select(&[
            "count".to_string(),
            "symbol".to_string(),
            "nope".to_string(),
        ]);
        assert_eq!(sel.columns.len(), 2);
        assert_eq!(sel.rows[0], vec!["2".to_string(), "A".to_string()]);
    }

    #[test]
    fn layout_sizes_columns_to_content() {
        let f = Fonts::load().unwrap();
        let t = TableData {
            title: "T".into(),
            columns: vec![col("a", "A", HAlign::Left), col("b", "B", HAlign::Right)],
            rows: vec![
                vec!["short".into(), "1".into()],
                vec!["a much longer cell".into(), "22".into()],
            ],
            footer: None,
        };
        let style = TableStyle {
            text_height: 2.5,
            line_width: 0.25,
            header_fill: None,
        };
        let (items, bb) = layout(&t, Point::new(10.0, 20.0), style, &f);
        assert!((bb.height() - 4.0 * 5.0).abs() < 1e-9);
        let long = f.width("a much longer cell", 2.5, false);
        assert!(bb.width() > long + f.width("22", 2.5, false));
        // Texts stay inside the box.
        for tr in crate::dl::texts(&items) {
            assert!(tr.at.x > bb.min.x && tr.at.x < bb.max.x);
            assert!(tr.at.y > bb.min.y && tr.at.y < bb.max.y);
        }
    }

    #[test]
    fn helpers() {
        assert_eq!(fmt_num(0.3, 2, 3), "0.30");
        assert_eq!(fmt_num(1.6, 0, 4), "1.6");
        assert_eq!(fmt_num(1.0, 0, 4), "1");
        assert_eq!(fmt_num(0.035, 3, 4), "0.035");
        assert_eq!(symbol(0), "A");
        assert_eq!(symbol(25), "Z");
        assert_eq!(symbol(26), "AA");
        assert_eq!(symbol(27), "AB");
    }
}

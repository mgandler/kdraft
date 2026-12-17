//! BOM commands: which columns a BOM table shows and under which
//! headings, which part field feeds a built-in column, what the lines are
//! grouped by, which lines a table shows, and saved setups ("templates")
//! that hold all of it together.
//!
//! One document refers to one board, so it has one BOM: the field
//! mapping and the grouping belong to the document, the columns and the
//! filter to each table (see `kdraft_doc::bom_mapping`).

use std::collections::BTreeMap;

use kdraft_board::bom::{self, BomMapping, FieldSource};
use kdraft_doc::{BomSetup, Item, TableColumn, TableKind};
use serde::Deserialize;

use crate::commands::{ids_arg, item_mut, spec};
use crate::error::{EngineError, R};
use crate::registry::{opt, req, ArgType as T, CommandKind::Edit, Outcome, Registry};
use crate::session::Session;

pub fn register(r: &mut Registry) {
    r.add(
        spec(
            "table.set_columns",
            "Table columns",
            Edit,
            "Sets the columns of tables, in order, each `key` or `key=HEADING` for a heading of your own. BOM keys: item, qty, refs, value, footprint, dnp, mount, side and field:<label> for a part field (`kdraft inspect` lists the fields a board has). An empty list follows the document's BOM columns, and then kdraft's own.",
            vec![
                opt("ids", T::IdList, "table ids (default: the selection)"),
                req(
                    "columns",
                    T::StringList,
                    "column keys, `key` or `key=HEADING`",
                ),
            ],
        ),
        table_set_columns,
    );
    r.add(
        spec(
            "table.set_filter",
            "Table filter",
            Edit,
            "Sets which BOM lines a table shows: conditions that must all hold, written `key=value`, `key!=value`, `key~value` (contains), `key!~value`, with nothing after `=` for an empty cell and after `!=` for one that holds something. Keys: dnp, mount, side, value, footprint, field:<label>. An empty list shows every line. There is no `or`: use a second table. A condition the lines are not grouped by adds its key to the document's grouping, which changes the group keys and so the stored item numbers; the result says when that happened.",
            vec![
                opt("ids", T::IdList, "table ids (default: the selection)"),
                req(
                    "filter",
                    T::StringList,
                    "conditions, e.g. [\"mount=smd\", \"dnp=no\"]",
                ),
            ],
        ),
        table_set_filter,
    );
    r.add(
        spec(
            "document.set_bom_field",
            "BOM field mapping",
            Edit,
            "Which part field fills a built-in BOM column: a field name (loosely matched, so `Part Number` finds `PART_NUMBER`), `own` for the column's own text whatever it holds, or null for kdraft's choice (its own text, or a field that reads like the column when every part leaves it empty). The grouping follows the mapping, so lines regroup and item numbers are carried over as far as they can be.",
            vec![
                req(
                    "column",
                    T::Enum {
                        values: &["value", "footprint"],
                    },
                    "the column to fill",
                ),
                opt(
                    "field",
                    T::String,
                    "field name, `own`, or null for automatic",
                ),
            ],
        ),
        document_set_bom_field,
    );
    r.add(
        spec(
            "document.set_bom_group",
            "BOM grouping",
            Edit,
            "What the BOM groups parts by, in order: value, footprint, dnp, mount, side, or field:<label>. An empty list gives one line per part; null restores kdraft's own grouping (dnp, value, footprint). A part whose grouping field is empty stays on a line of its own, so nothing is merged by what the board does not say. Item numbers are carried over by the references the lines share.",
            vec![opt(
                "group",
                T::StringList,
                "grouping keys; [] for one line per part, null for kdraft's own",
            )],
        ),
        document_set_bom_group,
    );
    r.add(
        spec(
            "document.set_bom_columns",
            "BOM columns of the document",
            Edit,
            "The columns BOM tables show when they choose none themselves, as in table.set_columns. An empty list restores kdraft's own set (item, qty, refs, value, footprint, and dnp when parts are left off).",
            vec![req(
                "columns",
                T::StringList,
                "column keys, `key` or `key=HEADING`",
            )],
        ),
        document_set_bom_columns,
    );
    r.add(
        spec(
            "document.set_bom_filter",
            "BOM filter of the document",
            Edit,
            "The filter BOM tables use when they have none themselves, as in table.set_filter.",
            vec![req("filter", T::StringList, "conditions")],
        ),
        document_set_bom_filter,
    );
    r.add(
        spec(
            "table.split",
            "Split across pages",
            Edit,
            "Splits a BOM table that does not fit: this table keeps the rows that fit on its page (or `rows` of them) and a continuation table with the same columns, filter and style takes the rest, on the next page (a new one is added when there is none, or `page` says where). The continuation ends the table (`rest`), so lines added later land in it rather than falling off the end. Item numbers are shared, so a part keeps its number in whichever chunk shows it.",
            vec![
                opt("id", T::Id, "table id (default: the selection)"),
                opt(
                    "rows",
                    T::Integer,
                    "rows to keep here (default: as many as fit on the page)",
                ),
                opt("page", T::Id, "page for the continuation (default: the next page)"),
            ],
        ),
        table_split,
    );
    r.add(
        spec(
            "table.set_rows",
            "Table rows",
            Edit,
            "Which rows of the BOM a table shows: `start` (0 is the first) and `count`, or `count` null for every row from `start` to the end. Both null: the table shows every row again, and any continuation of it is left as it is.",
            vec![
                opt("ids", T::IdList, "table ids (default: the selection)"),
                opt("start", T::Integer, "first row, 0-based"),
                opt("count", T::Integer, "rows shown; null: to the end"),
            ],
        ),
        table_set_rows,
    );
    r.add(
        spec(
            "bom.save_template",
            "Save BOM template",
            Edit,
            "Saves the BOM setup under a name, for this and other documents: the columns with their headings (of `table` when given, else the document's), the field mapping, the grouping and the filter. Saving under the name of an existing template replaces it. Templates are kept in the shared settings file, next to the layer palettes.",
            vec![
                req("name", T::String, "template name"),
                opt("table", T::Id, "take the columns and filter from this table"),
            ],
        ),
        bom_save_template,
    );
    r.add(
        spec(
            "bom.apply_template",
            "Apply BOM template",
            Edit,
            "Applies a saved BOM setup: the document takes its field mapping and grouping, and the named tables (default: every BOM table) its columns and filter. `kdraft` is the built-in starting setup.",
            vec![
                req("name", T::String, "template name"),
                opt("ids", T::IdList, "BOM table ids (default: all BOM tables)"),
            ],
        ),
        bom_apply_template,
    );
    r.add(
        spec(
            "bom.delete_template",
            "Delete BOM template",
            Edit,
            "Removes a saved BOM setup from the settings.",
            vec![req("name", T::String, "template name")],
        ),
        bom_delete_template,
    );
    r.add(
        spec(
            "bom.rename_template",
            "Rename BOM template",
            Edit,
            "Renames a saved BOM setup.",
            vec![
                req("name", T::String, "template name"),
                req("to", T::String, "new name"),
            ],
        ),
        bom_rename_template,
    );
}

/// Name of the built-in setup: kdraft's own starting point, which can be
/// applied and saved under another name but not overwritten.
pub const BUILTIN: &str = "kdraft";

fn columns_of(list: &[String]) -> Vec<TableColumn> {
    list.iter()
        .map(|c| TableColumn::parse(c))
        .filter(|c| !c.key.is_empty())
        .collect()
}

/// Refuses conditions that are not conditions, or that test something a
/// BOM line cannot be grouped by.
fn check_filter(filter: &[String]) -> R<()> {
    for c in filter {
        if let Some(e) = bom::cond_error(c) {
            return Err(EngineError::invalid(e));
        }
    }
    Ok(())
}

/// The state a BOM change is measured against: the lines, their numbers
/// by key, and which grouping keys the filters added.
struct Before {
    lines: Vec<bom::BomLine>,
    numbers: BTreeMap<String, usize>,
    tag: &'static str,
    added: Vec<(String, String)>,
}

fn before(s: &Session) -> Before {
    let bom = s.effective_bom();
    let stored = kdraft_doc::bom_numbers(s.doc(), bom.source.tag());
    let nums = bom::number_lines(&bom.lines, &stored);
    let numbers = bom
        .lines
        .iter()
        .zip(&nums)
        .map(|(l, n)| (l.key(), *n))
        .collect();
    Before {
        lines: bom.lines.clone(),
        numbers,
        tag: bom.source.tag(),
        added: kdraft_doc::bom_filter_group_keys(s.doc()),
    }
}

/// Carries the item numbers over to the regrouped lines and says what the
/// change did beyond what was asked for.
fn after(s: &mut Session, b: Before) -> Outcome {
    let mut out = Outcome::default();
    let bom = s.effective_bom();
    let regrouped = bom.lines.iter().map(|l| l.key()).collect::<Vec<_>>()
        != b.lines.iter().map(|l| l.key()).collect::<Vec<_>>();
    if regrouped && !b.numbers.is_empty() {
        let carried = bom::carry_numbers(&b.lines, &b.numbers, &bom.lines);
        let kept = carried.len();
        let mut d = s.doc().clone();
        if kdraft_doc::set_bom_numbers(&mut d, b.tag, &carried) {
            s.set_doc(d);
        }
        out = out.msg(format!(
            "the BOM regrouped: {} line(s) now, {kept} item number(s) carried over",
            bom.lines.len()
        ));
    }
    // A filter that needs a grouping key the document does not have adds
    // it; that is never silent.
    let added = kdraft_doc::bom_filter_group_keys(s.doc());
    for (k, id) in &added {
        if !b.added.iter().any(|(x, _)| x == k) {
            out = out.msg(format!(
                "the BOM is now grouped by {k} as well, because the filter of table {id} tests it (without it one group could be counted whole in two tables)"
            ));
        }
    }
    for (k, _) in &b.added {
        if !added.iter().any(|(x, _)| x == k) {
            out = out.msg(format!(
                "the BOM is no longer grouped by {k}: no table's filter tests it any more"
            ));
        }
    }
    for n in &bom.notes {
        out = out.msg(n.clone());
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnsArgs {
    ids: Option<Vec<String>>,
    columns: Vec<String>,
}

fn table_set_columns(s: &mut Session, a: ColumnsArgs) -> R<Outcome> {
    let cols = columns_of(&a.columns);
    let (pi, ids) = ids_arg(s, a.ids)?;
    let mut changed = Vec::new();
    for id in &ids {
        match item_mut(s, pi, id)? {
            Item::Table(t) => {
                t.columns = cols.clone();
                changed.push(id.clone());
            }
            _ => return Err(EngineError::invalid(format!("item {id} is not a table"))),
        }
    }
    Ok(Outcome::changed(changed))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilterArgs {
    ids: Option<Vec<String>>,
    filter: Vec<String>,
}

fn table_set_filter(s: &mut Session, a: FilterArgs) -> R<Outcome> {
    check_filter(&a.filter)?;
    let b = before(s);
    let (pi, ids) = ids_arg(s, a.ids)?;
    let mut changed = Vec::new();
    for id in &ids {
        match item_mut(s, pi, id)? {
            Item::Table(t) if t.kind == TableKind::Bom => {
                t.filter = a.filter.clone();
                changed.push(id.clone());
            }
            _ => {
                return Err(EngineError::invalid(format!(
                    "item {id} is not a BOM table"
                )))
            }
        }
    }
    let mut out = after(s, b);
    out.changed = changed.iter().map(|i| i.to_string()).collect();
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldArgs {
    column: String,
    field: Option<String>,
}

fn document_set_bom_field(s: &mut Session, a: FieldArgs) -> R<Outcome> {
    let f = match a.field.as_deref().map(str::trim) {
        None | Some("") => FieldSource::Auto,
        Some(x) => FieldSource::parse(x),
    };
    let b = before(s);
    {
        let m: &mut BomMapping = &mut s.doc_mut().bom.mapping;
        match a.column.as_str() {
            "value" => m.value = f,
            "footprint" => m.footprint = f,
            c => return Err(EngineError::invalid(format!("no BOM column {c:?} to fill"))),
        }
    }
    s.doc_mut().bom.name = None;
    Ok(after(s, b))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupArgs {
    group: Option<Vec<String>>,
}

fn document_set_bom_group(s: &mut Session, a: GroupArgs) -> R<Outcome> {
    if let Some(g) = &a.group {
        for k in g {
            if !bom::COND_KEYS.contains(&k.as_str()) && !k.starts_with(bom::FIELD_PREFIX) {
                return Err(EngineError::invalid(format!(
                    "the BOM cannot be grouped by {k:?}: use {} or field:<label>",
                    bom::COND_KEYS.join(", ")
                )));
            }
        }
    }
    let b = before(s);
    s.doc_mut().bom.mapping.group = a.group;
    s.doc_mut().bom.name = None;
    Ok(after(s, b))
}

fn document_set_bom_columns(s: &mut Session, a: ColumnsArgs) -> R<Outcome> {
    if a.ids.is_some() {
        return Err(EngineError::invalid(
            "document.set_bom_columns takes no ids; use table.set_columns for one table",
        ));
    }
    s.doc_mut().bom.columns = columns_of(&a.columns);
    s.doc_mut().bom.name = None;
    Ok(Outcome::default())
}

fn document_set_bom_filter(s: &mut Session, a: FilterArgs) -> R<Outcome> {
    if a.ids.is_some() {
        return Err(EngineError::invalid(
            "document.set_bom_filter takes no ids; use table.set_filter for one table",
        ));
    }
    check_filter(&a.filter)?;
    let b = before(s);
    s.doc_mut().bom.filter = a.filter;
    s.doc_mut().bom.name = None;
    Ok(after(s, b))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    name: String,
    table: Option<String>,
}

fn bom_save_template(s: &mut Session, a: SaveArgs) -> R<Outcome> {
    let name = a.name.trim().to_string();
    if name.is_empty() {
        return Err(EngineError::invalid("a template needs a name"));
    }
    if name == BUILTIN {
        return Err(EngineError::invalid(format!(
            "{BUILTIN:?} is kdraft's own setup; choose another name"
        )));
    }
    let mut setup = s.doc().bom.named(Some(&name));
    if let Some(id) = &a.table {
        let id = kdraft_doc::Id(id.clone());
        let (pi, _) = s
            .find_item(&id)
            .ok_or_else(|| kdraft_doc::OpError::NoSuchItem(id.to_string()))?;
        match s.doc().pages[pi].item(&id) {
            Some(Item::Table(t)) if t.kind == TableKind::Bom => {
                if !t.columns.is_empty() {
                    setup.columns = t.columns.clone();
                }
                if !t.filter.is_empty() {
                    setup.filter = t.filter.clone();
                }
            }
            _ => {
                return Err(EngineError::invalid(format!(
                    "item {id} is not a BOM table"
                )))
            }
        }
    }
    s.bom_setups.retain(|b| b.name.as_deref() != Some(&name));
    s.bom_setups.push(setup);
    s.bom_setups_rev += 1;
    // The document now follows a template by name (until it is edited).
    s.doc_mut().bom.name = Some(name.clone());
    Ok(Outcome::default().msg(format!("BOM template {name:?} saved")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    name: String,
    ids: Option<Vec<String>>,
}

fn bom_apply_template(s: &mut Session, a: ApplyArgs) -> R<Outcome> {
    let setup = s.bom_setup(&a.name).ok_or_else(|| {
        EngineError::invalid(format!(
            "no BOM template {:?} (saved: {})",
            a.name,
            s.bom_setup_names().join(", ")
        ))
    })?;
    check_filter(&setup.filter)?;
    let b = before(s);
    let ids: Vec<kdraft_doc::Id> = match a.ids {
        Some(v) => v.into_iter().map(kdraft_doc::Id).collect(),
        None => s
            .doc()
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .filter_map(|i| match i {
                Item::Table(t) if t.kind == TableKind::Bom => Some(t.id.clone()),
                _ => None,
            })
            .collect(),
    };
    {
        let d = s.doc_mut();
        d.bom = setup.clone();
        for p in &mut d.pages {
            for it in &mut p.items {
                if let Item::Table(t) = it {
                    if t.kind == TableKind::Bom && ids.contains(&t.id) {
                        t.columns = setup.columns.clone();
                        t.filter = setup.filter.clone();
                    }
                }
            }
        }
    }
    let n = ids.len();
    let mut out = after(s, b);
    out.changed = ids.iter().map(|i| i.to_string()).collect();
    Ok(out.msg(format!("BOM template {:?} applied to {n} table(s)", a.name)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameArgs {
    name: String,
}

fn bom_delete_template(s: &mut Session, a: NameArgs) -> R<Outcome> {
    if !s
        .bom_setups
        .iter()
        .any(|b| b.name.as_deref() == Some(&a.name))
    {
        return Err(EngineError::invalid(format!(
            "no BOM template {:?}",
            a.name
        )));
    }
    s.bom_setups.retain(|b| b.name.as_deref() != Some(&a.name));
    s.bom_setups_rev += 1;
    if s.doc().bom.name.as_deref() == Some(&a.name) {
        s.doc_mut().bom.name = None;
    }
    Ok(Outcome::default().msg(format!("BOM template {:?} deleted", a.name)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameArgs {
    name: String,
    to: String,
}

fn bom_rename_template(s: &mut Session, a: RenameArgs) -> R<Outcome> {
    let to = a.to.trim().to_string();
    if to.is_empty() || to == BUILTIN {
        return Err(EngineError::invalid(
            "a template needs a name of its own (not empty, not kdraft)",
        ));
    }
    let Some(i) = s
        .bom_setups
        .iter()
        .position(|b| b.name.as_deref() == Some(&a.name))
    else {
        return Err(EngineError::invalid(format!(
            "no BOM template {:?}",
            a.name
        )));
    };
    s.bom_setups[i].name = Some(to.clone());
    s.bom_setups_rev += 1;
    if s.doc().bom.name.as_deref() == Some(&a.name) {
        s.doc_mut().bom.name = Some(to.clone());
    }
    Ok(Outcome::default().msg(format!("BOM template {:?} renamed to {to:?}", a.name)))
}

/// kdraft's own setup, offered as the starting template.
pub fn builtin_setup() -> BomSetup {
    BomSetup {
        name: Some(BUILTIN.to_string()),
        mapping: BomMapping::default(),
        columns: Vec::new(),
        filter: Vec::new(),
    }
}

// ---------------------------------------------------------- split

/// The lines a table shows, as indices into the BOM, and the chunk of
/// them it holds.
fn table_rows(s: &Session, t: &kdraft_doc::Table, bom: &bom::Bom) -> (Vec<usize>, usize, usize) {
    let filter = kdraft_render::table::bom_filter_of(t, s.doc()).to_vec();
    let shown = kdraft_render::table::bom_rows(bom, &filter);
    let (start, count) = t.rows.unwrap_or((0, shown.len()));
    let start = start.min(shown.len());
    let count = count.min(shown.len() - start);
    (shown, start, count)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitArgs {
    id: Option<String>,
    rows: Option<usize>,
    page: Option<String>,
}

fn table_split(s: &mut Session, a: SplitArgs) -> R<Outcome> {
    let (pi, id) = crate::commands::one_id(s, a.id)?;
    let Some(Item::Table(t)) = s.doc().pages[pi].item(&id).cloned() else {
        return Err(EngineError::invalid(format!("item {id} is not a table")));
    };
    if t.kind != TableKind::Bom {
        return Err(EngineError::invalid(
            "only BOM tables are split across pages",
        ));
    }
    let bom = s.effective_bom();
    let (shown, start, count) = table_rows(s, &t, &bom);
    if count < 2 {
        return Err(EngineError::invalid(
            "this table holds one row or none: there is nothing to split",
        ));
    }
    // As many rows as fit under the table on its page, unless asked.
    let keep = match a.rows {
        Some(n) => n,
        None => {
            let style = kdraft_doc::Item::Table(t.clone()).effective_style(&s.doc().styles);
            let th = style.text_height.unwrap_or(s.doc().styles.text_height);
            let lines: Vec<&bom::BomLine> = shown[start..start + count]
                .iter()
                .map(|i| &bom.lines[*i])
                .collect();
            let heights = kdraft_doc::bom_line_heights(&lines, th);
            let area = s
                .drawing_area(pi)
                .ok_or_else(|| EngineError::invalid("this page has no drawing area to measure"))?;
            kdraft_doc::rows_that_fit(&heights, t.at.y, &area, th)
        }
    };
    let keep = keep.clamp(1, count - 1);
    // The continuation goes on the next page, or on the page asked for.
    let target = match &a.page {
        Some(p) => s
            .page_index(&kdraft_doc::Id(p.clone()))
            .ok_or_else(|| kdraft_doc::OpError::NoSuchPage(p.clone()))?,
        None if pi + 1 < s.doc().pages.len() => pi + 1,
        None => {
            let title = match &s.doc().pages[pi].title {
                Some(t) => format!("{t} (cont.)"),
                None => "Bill of materials (cont.)".to_string(),
            };
            let size = s.doc().pages[pi].size.clone();
            let page = kdraft_doc::Page::new(&title, size);
            let d = kdraft_doc::ops::add_page(s.doc(), page, Some(pi + 1))?;
            s.set_doc(d);
            pi + 1
        }
    };
    let mut cont = t.clone();
    cont.id = kdraft_doc::Id::new_v4();
    cont.rows = Some((start + keep, kdraft_doc::ROWS_REST));
    // Item numbers live on one table; a continuation holds none.
    cont.bom_items.clear();
    cont.bom_source = None;
    let cont_id = cont.id.0.clone();
    {
        let d = s.doc_mut();
        if let Some(Item::Table(x)) = d.pages[pi].items.iter_mut().find(|i| i.id() == Some(&id)) {
            x.rows = Some((start, keep));
        }
        d.pages[target].items.push(Item::Table(cont));
    }
    s.selection.items = vec![kdraft_doc::Id(cont_id.clone())];
    s.selection.page = Some(s.doc().pages[target].id.clone());
    Ok(Outcome::created([cont_id]).msg(format!(
        "rows {}..{} stay here, the rest ({}) go on page {}",
        start + 1,
        start + keep,
        count - keep,
        target + 1
    )))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowsArgs {
    ids: Option<Vec<String>>,
    start: Option<usize>,
    count: Option<usize>,
}

fn table_set_rows(s: &mut Session, a: RowsArgs) -> R<Outcome> {
    let (pi, ids) = ids_arg(s, a.ids)?;
    let rows = a
        .start
        .map(|start| (start, a.count.unwrap_or(kdraft_doc::ROWS_REST)));
    let mut changed = Vec::new();
    for id in &ids {
        match item_mut(s, pi, id)? {
            Item::Table(t) => {
                t.rows = rows;
                changed.push(id.clone());
            }
            _ => return Err(EngineError::invalid(format!("item {id} is not a table"))),
        }
    }
    Ok(Outcome::changed(changed))
}

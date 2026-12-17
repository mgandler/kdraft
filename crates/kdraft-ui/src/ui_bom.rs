//! The inspector's BOM sections: which columns a BOM table shows and
//! under which headings, which part field fills a built-in column, what
//! the lines are grouped by, which lines this table shows, and the saved
//! setups ("templates") that hold all of it.
//!
//! The field mapping and the grouping belong to the document (one board
//! per document, so one BOM); the columns and the filter to this table.

use eframe::egui::{self, Vec2};
use kdraft_doc::{Table, TableColumn};
use serde_json::{json, Value};

use crate::app::App;
use crate::icons::Icon;
use crate::strings as S;
use crate::theme::text;
use crate::widgets as w;

/// Conditions offered as controls rather than typed by hand.
const QUICK: [(&str, &str); 6] = [
    ("dnp=no", "Fitted only"),
    ("dnp=yes", "DNP only"),
    ("mount=smd", "SMD"),
    ("mount=through_hole", "Through hole"),
    ("side=front", "Front"),
    ("side=back", "Back"),
];

/// Does `key` answer the search `q`? Loose, as the field mapping is:
/// case, spaces, dashes and underscores are ignored, the `field:` prefix
/// is not part of the name, and a match anywhere in it counts, so "part"
/// finds `Part Number` and `Supplier Part Number 1`.
pub fn field_matches(key: &str, q: &str) -> bool {
    use kdraft_board::bom::{norm_field, FIELD_PREFIX};
    let q = norm_field(q);
    if q.is_empty() {
        return true;
    }
    let name = key.strip_prefix(FIELD_PREFIX).unwrap_or(key);
    norm_field(name).contains(&q) || norm_field(key).contains(&q)
}

impl App {
    /// Everything about a BOM table, under the Table section.
    pub(crate) fn bom_sections(&mut self, ui: &mut egui::Ui, t: &Table) {
        // The BOM and its field list are built once for the whole
        // section: every row below would otherwise ask for them again.
        let bom = self.bom();
        let fields = bom.fields();
        // From where the text comes, how the lines are grouped, which
        // columns, which lines: document-wide settings first, then the
        // two that belong to this table.
        self.bom_template_row(ui);
        self.bom_mapping_rows(ui, &fields);
        self.bom_group_rows(ui, &fields);
        self.bom_columns_rows(ui, t, &bom, &fields);
        self.bom_filter_rows(ui, t, &bom);
        self.bom_notes(ui, &bom);
    }

    /// The BOM a table shows (with the document's mapping and grouping).
    fn bom(&self) -> std::sync::Arc<kdraft_board::bom::Bom> {
        self.s.effective_bom()
    }

    fn small(&mut self, ui: &mut egui::Ui, text: &str, warn: bool) {
        let c = if warn {
            self.tokens().warning
        } else {
            self.tokens().text_secondary
        };
        ui.label(
            egui::RichText::new(text)
                .font(crate::theme::text::small())
                .color(c),
        );
    }

    /// Saved setups: apply one, save this one, rename or delete it.
    fn bom_template_row(&mut self, ui: &mut egui::Ui) {
        let names = self.s.bom_setup_names();
        let cur = self
            .s
            .doc()
            .bom
            .name
            .clone()
            .unwrap_or_else(|| S::BOM_TEMPLATE_NONE.to_string());
        let mut shown: Vec<String> = vec![S::BOM_TEMPLATE_NONE.to_string()];
        shown.extend(names.iter().cloned());
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_TEMPLATE);
            let refs: Vec<&str> = shown.iter().map(String::as_str).collect();
            if let Some(k) = w::dropdown(ui, "bom-template", &cur, &refs, 120.0) {
                if k > 0 {
                    self.cmd("bom.apply_template", json!({ "name": shown[k] }));
                }
            }
            let known = self.s.doc().bom.name.clone();
            if w::icon_button(
                ui,
                Icon::Trash,
                S::BOM_TEMPLATE_DELETE,
                None,
                known.is_some(),
                false,
            )
            .clicked()
            {
                if let Some(n) = known {
                    self.cmd("bom.delete_template", json!({ "name": n }));
                }
            }
        });
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_TEMPLATE_SAVE);
            if let Some(name) = w::text_field_named(
                ui,
                "bom-template-save",
                "",
                150.0,
                S::BOM_TEMPLATE_HINT,
                Some(S::BOM_TEMPLATE_SAVE),
            ) {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    let table = self.selected_table_id();
                    let mut args = json!({ "name": name });
                    if let Some(t) = table {
                        args["table"] = Value::String(t);
                    }
                    self.cmd("bom.save_template", args);
                }
            }
        });
    }

    /// Id of the selected table, if one table is selected.
    fn selected_table_id(&self) -> Option<String> {
        let items = self.selected_items();
        match items.as_slice() {
            [kdraft_doc::Item::Table(t)] => Some(t.id.0.clone()),
            _ => None,
        }
    }

    /// The columns of this table: tick, reorder, rename.
    fn bom_columns_rows(
        &mut self,
        ui: &mut egui::Ui,
        t: &Table,
        bom: &kdraft_board::bom::Bom,
        fields: &[String],
    ) {
        let all = kdraft_render::table::bom_columns_of_fields(fields);
        let shown: Vec<TableColumn> =
            kdraft_render::table::bom_columns_of(t, self.s.doc(), bom).into_owned();
        let own = !t.columns.is_empty();
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_COLUMNS);
            if w::button(ui, None, S::BOM_COLUMNS_RESET, false, own).clicked() {
                self.cmd("table.set_columns", json!({ "columns": [] }));
            }
        });
        if !own {
            let doc = !self.s.doc().bom.columns.is_empty();
            self.small(
                ui,
                if doc {
                    S::BOM_COLUMNS_FROM_DOC
                } else {
                    S::BOM_COLUMNS_DEFAULT
                },
                false,
            );
        }
        let mut next: Option<Vec<String>> = None;
        // The chosen columns first, in order, then what can be added.
        for (i, c) in shown.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut on = true;
                if ui.checkbox(&mut on, "").changed() && !on {
                    let mut v: Vec<String> = shown.iter().map(|c| c.as_text()).collect();
                    v.remove(i);
                    next = Some(v);
                }
                ui.add_sized(
                    [96.0, 20.0],
                    egui::Label::new(egui::RichText::new(&c.key).font(text::body()))
                        .selectable(false),
                );
                if let Some(title) = w::text_field_named(
                    ui,
                    ("bom-col", &c.key),
                    c.title.as_deref().unwrap_or(""),
                    76.0,
                    S::BOM_COLUMN_HEADING,
                    Some(S::BOM_COLUMN_HEADING),
                ) {
                    let mut v: Vec<String> = shown.iter().map(|c| c.as_text()).collect();
                    v[i] = if title.trim().is_empty() {
                        c.key.clone()
                    } else {
                        format!("{}={}", c.key, title.trim())
                    };
                    next = Some(v);
                }
                if w::icon_button(ui, Icon::Raise, S::BOM_COLUMN_UP, None, i > 0, false).clicked() {
                    let mut v: Vec<String> = shown.iter().map(|c| c.as_text()).collect();
                    v.swap(i - 1, i);
                    next = Some(v);
                }
                if w::icon_button(
                    ui,
                    Icon::Lower,
                    S::BOM_COLUMN_DOWN,
                    None,
                    i + 1 < shown.len(),
                    false,
                )
                .clicked()
                {
                    let mut v: Vec<String> = shown.iter().map(|c| c.as_text()).collect();
                    v.swap(i, i + 1);
                    next = Some(v);
                }
            });
        }
        // The columns that could be added are behind a toggle: a board
        // can carry dozens of fields.
        let rest: Vec<String> = all
            .iter()
            .filter(|k| !shown.iter().any(|c| &c.key == *k))
            .cloned()
            .collect();
        if self.bom_cols_expanded {
            let q = self.search_row(ui, "bom-col-search", true, rest.len());
            let rest: Vec<String> = rest
                .iter()
                .filter(|k| field_matches(k, &q))
                .cloned()
                .collect();
            if rest.is_empty() {
                self.small(ui, S::BOM_SEARCH_NONE, false);
            }
            for key in &rest {
                ui.horizontal(|ui| {
                    let mut on = false;
                    if ui.checkbox(&mut on, "").changed() && on {
                        let mut v: Vec<String> = shown.iter().map(|c| c.as_text()).collect();
                        v.push(key.clone());
                        next = Some(v);
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(key.as_str())
                                .font(text::body())
                                .color(self.tokens().text_secondary),
                        )
                        .selectable(false),
                    );
                });
            }
        }
        if !rest.is_empty() {
            let label = if self.bom_cols_expanded {
                S::BOM_COLUMNS_FEWER.to_string()
            } else {
                format!("{} ({})", S::BOM_COLUMNS_MORE, rest.len())
            };
            if w::disclosure(ui, &label, self.bom_cols_expanded) {
                self.bom_cols_expanded = !self.bom_cols_expanded;
                // A search that outlives its list hides what the next
                // one is looking for.
                self.bom_cols_search.clear();
            }
        }
        if let Some(v) = next {
            self.cmd("table.set_columns", json!({ "columns": v }));
        }
    }

    /// Which rows of the BOM this table shows, and the way to split it
    /// across pages when it does not fit.
    pub(crate) fn bom_rows_row(&mut self, ui: &mut egui::Ui, t: &Table) {
        let bom = self.bom();
        let filter = kdraft_render::table::bom_filter_of(t, self.s.doc()).to_vec();
        let shown = kdraft_render::table::bom_rows(&bom, &filter).len();
        let text = match t.rows {
            Some((start, n)) if n == kdraft_doc::ROWS_REST || start.saturating_add(n) >= shown => {
                format!(
                    "{} {}-{} ({})",
                    S::BOM_ROWS,
                    start + 1,
                    shown,
                    S::BOM_ROWS_REST
                )
            }
            Some((start, n)) => format!(
                "{} {}-{} / {shown}",
                S::BOM_ROWS,
                start + 1,
                start.saturating_add(n)
            ),
            None => format!("{} 1-{shown}", S::BOM_ROWS),
        };
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_ROWS_LABEL);
            ui.label(egui::RichText::new(text).font(text::small()));
        });
        ui.horizontal(|ui| {
            Self::label_row(ui, "");
            if w::button(ui, None, S::BOM_SPLIT, false, shown > 1).clicked() {
                self.cmd("table.split", json!({ "id": t.id.0 }));
            }
            if w::button(ui, None, S::BOM_ROWS_ALL, false, t.rows.is_some()).clicked() {
                self.cmd("table.set_rows", json!({ "ids": [t.id.0] }));
            }
        });
    }

    /// A search box over a list of fields; returns what is typed. The
    /// text belongs to the list that is open and is forgotten when it
    /// closes.
    fn search_row(&mut self, ui: &mut egui::Ui, id: &str, columns: bool, n: usize) -> String {
        let cur = if columns {
            self.bom_cols_search.clone()
        } else {
            self.bom_group_search.clone()
        };
        let hint = format!("{} ({n})", S::BOM_SEARCH);
        ui.horizontal(|ui| {
            let mut text = cur.clone();
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(egui::Id::unique(("bom-search", id)))
                    .hint_text(&hint)
                    .desired_width(150.0)
                    .font(text::body()),
            );
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, S::BOM_SEARCH));
            if text != cur {
                if columns {
                    self.bom_cols_search = text.clone();
                } else {
                    self.bom_group_search = text.clone();
                }
            }
            if !text.is_empty()
                && w::icon_button(ui, Icon::Close, S::BOM_SEARCH_CLEAR, None, true, false).clicked()
            {
                text.clear();
                if columns {
                    self.bom_cols_search.clear();
                } else {
                    self.bom_group_search.clear();
                }
            }
            text
        })
        .inner
    }

    /// Which lines this table shows.
    fn bom_filter_rows(&mut self, ui: &mut egui::Ui, t: &Table, bom: &kdraft_board::bom::Bom) {
        let filter: Vec<String> = kdraft_render::table::bom_filter_of(t, self.s.doc()).to_vec();
        let own = !t.filter.is_empty();
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_FILTER);
            if w::button(ui, None, S::BOM_FILTER_CLEAR, false, !filter.is_empty()).clicked() {
                self.cmd("table.set_filter", json!({ "filter": [] }));
            }
        });
        let mut next: Option<Vec<String>> = None;
        // The common conditions are chips, so nobody has to spell them.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (cond, label) in QUICK {
                let on = filter.iter().any(|c| c == cond);
                if w::chip(ui, label, on, true).clicked() {
                    let mut v = filter.clone();
                    v.retain(|c| c != cond);
                    if !on {
                        // One mount type, one side, one DNP state at a time.
                        let key = cond.split('=').next().unwrap_or("");
                        v.retain(|c| !c.starts_with(&format!("{key}=")));
                        v.push(cond.to_string());
                    }
                    next = Some(v);
                }
            }
        });
        let rest: Vec<String> = filter
            .iter()
            .filter(|c| !QUICK.iter().any(|(q, _)| q == *c))
            .cloned()
            .collect();
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_FILTER_MORE);
            if let Some(text) = w::text_field_named(
                ui,
                ("bom-filter", &t.id.0),
                &rest.join(", "),
                150.0,
                S::BOM_FILTER_HINT,
                Some(S::BOM_FILTER_MORE),
            ) {
                let mut v: Vec<String> = filter
                    .iter()
                    .filter(|c| QUICK.iter().any(|(q, _)| q == *c))
                    .cloned()
                    .collect();
                v.extend(
                    text.split(',')
                        .map(str::trim)
                        .filter(|c| !c.is_empty())
                        .map(str::to_string),
                );
                next = Some(v);
            }
        });
        if !filter.is_empty() {
            let n = kdraft_render::table::bom_rows(bom, &filter).len();
            let total = bom.lines.len();
            let from = if own {
                S::BOM_FILTER_SHOWS
            } else {
                S::BOM_FILTER_FROM_DOC
            };
            self.small(ui, &format!("{from} {n}/{total}"), false);
        }
        if let Some(v) = next {
            self.cmd("table.set_filter", json!({ "filter": v }));
        }
    }

    /// Which field fills VALUE and FOOTPRINT (document-wide).
    fn bom_mapping_rows(&mut self, ui: &mut egui::Ui, fields: &[String]) {
        for (key, label) in [
            ("value", S::BOM_VALUE_FROM),
            ("footprint", S::BOM_FOOTPRINT_FROM),
        ] {
            let m = &self.s.doc().bom.mapping;
            let cur = match key {
                "value" => m.value.as_text().to_string(),
                _ => m.footprint.as_text().to_string(),
            };
            let mut names: Vec<String> = vec![
                kdraft_board::bom::AUTO.to_string(),
                kdraft_board::bom::OWN.to_string(),
            ];
            names.extend(fields.iter().cloned());
            ui.horizontal(|ui| {
                Self::label_row(ui, label);
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                if let Some(k) = w::dropdown(ui, ("bom-map", key), &cur, &refs, 130.0) {
                    let v = if k == 0 {
                        Value::Null
                    } else {
                        Value::String(names[k].clone())
                    };
                    self.cmd(
                        "document.set_bom_field",
                        json!({ "column": key, "field": v }),
                    );
                }
            });
        }
    }

    /// What the lines are grouped by (document-wide), with the keys a
    /// filter added marked as such.
    fn bom_group_rows(&mut self, ui: &mut egui::Ui, fields: &[String]) {
        let own = self.s.doc().bom.mapping.group_keys();
        let added = kdraft_doc::bom_filter_group_keys(self.s.doc());
        let all: Vec<String> = kdraft_board::bom::COND_KEYS
            .iter()
            .map(|s| s.to_string())
            .chain(
                fields
                    .iter()
                    .map(|f| format!("{}{f}", kdraft_board::bom::FIELD_PREFIX)),
            )
            .collect();
        ui.horizontal(|ui| {
            Self::label_row(ui, S::BOM_GROUP);
            let custom = self.s.doc().bom.mapping.group.is_some();
            if w::button(ui, None, S::BOM_GROUP_RESET, false, custom).clicked() {
                self.cmd("document.set_bom_group", json!({ "group": Value::Null }));
            }
        });
        let mut next: Option<Vec<String>> = None;
        let keys: Vec<String> = own
            .iter()
            .cloned()
            .chain(added.iter().map(|(k, _)| k.clone()))
            .collect();
        for (i, k) in keys.iter().enumerate() {
            let by_filter = added.iter().find(|(x, _)| x == k).map(|(_, id)| id.clone());
            ui.horizontal(|ui| {
                let mut on = true;
                let enabled = by_filter.is_none();
                let r = ui.add_enabled(enabled, egui::Checkbox::new(&mut on, ""));
                if r.changed() && !on {
                    let mut v = own.clone();
                    v.retain(|x| x != k);
                    next = Some(v);
                }
                ui.add_sized(
                    [110.0, 20.0],
                    egui::Label::new(egui::RichText::new(k.as_str()).font(text::body()))
                        .selectable(false),
                );
                if by_filter.is_some() {
                    w::badge(
                        ui,
                        S::BOM_GROUP_BY_FILTER,
                        self.tokens().warning,
                        self.tokens().panel,
                    );
                } else {
                    if w::icon_button(ui, Icon::Raise, S::BOM_COLUMN_UP, None, i > 0, false)
                        .clicked()
                    {
                        let mut v = own.clone();
                        v.swap(i - 1, i);
                        next = Some(v);
                    }
                    if w::icon_button(
                        ui,
                        Icon::Lower,
                        S::BOM_COLUMN_DOWN,
                        None,
                        i + 1 < own.len(),
                        false,
                    )
                    .clicked()
                    {
                        let mut v = own.clone();
                        v.swap(i, i + 1);
                        next = Some(v);
                    }
                }
            });
            if let Some(id) = by_filter {
                self.small(ui, &format!("{} {id}", S::BOM_GROUP_FILTER_NOTE), true);
            }
        }
        let rest: Vec<String> = all.iter().filter(|k| !keys.contains(k)).cloned().collect();
        if self.bom_group_expanded {
            let q = self.search_row(ui, "bom-group-search", false, rest.len());
            let rest: Vec<String> = rest
                .iter()
                .filter(|k| field_matches(k, &q))
                .cloned()
                .collect();
            if rest.is_empty() {
                self.small(ui, S::BOM_SEARCH_NONE, false);
            }
            for key in &rest {
                ui.horizontal(|ui| {
                    let mut on = false;
                    if ui.checkbox(&mut on, "").changed() && on {
                        let mut v = own.clone();
                        v.push(key.clone());
                        next = Some(v);
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(key.as_str())
                                .font(text::body())
                                .color(self.tokens().text_secondary),
                        )
                        .selectable(false),
                    );
                });
            }
        }
        if !rest.is_empty() {
            let label = if self.bom_group_expanded {
                S::BOM_COLUMNS_FEWER.to_string()
            } else {
                format!("{} ({})", S::BOM_GROUP_MORE, rest.len())
            };
            if w::disclosure(ui, &label, self.bom_group_expanded) {
                self.bom_group_expanded = !self.bom_group_expanded;
                self.bom_group_search.clear();
            }
        }
        if own.is_empty() {
            self.small(ui, S::BOM_GROUP_NONE, false);
        }
        if let Some(v) = next {
            self.cmd("document.set_bom_group", json!({ "group": v }));
        }
    }

    /// What the BOM had to decide: a column filled from a field, one left
    /// empty, a grouping field the board does not have.
    fn bom_notes(&mut self, ui: &mut egui::Ui, bom: &kdraft_board::bom::Bom) {
        let notes: Vec<String> = bom.notes.clone();
        for n in notes {
            self.small(ui, &n, true);
        }
    }
}

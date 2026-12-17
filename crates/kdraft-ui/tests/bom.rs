//! The inspector's BOM setup: the field that fills the VALUE column, the
//! columns with their headings, the grouping (with the key a filter
//! added), the filter chips, and templates.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use kdraft_doc::{Item, TableKind};
use kdraft_engine::Session;
use kdraft_ui::strings as S;
use kdraft_ui::App;
use serde_json::json;

fn board() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-bom.kicad_pcb")
}

fn harness() -> Harness<'static, App> {
    let ctx = egui::Context::default();
    Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1100.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(
            |ui, app: &mut App| app.show(ui),
            App::new(&ctx, Session::empty().unwrap(), false),
        )
}

fn wait(h: &mut Harness<'_, App>, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(h.state()) && t.elapsed() < Duration::from_secs(30) {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(f(h.state()), "{what}: not reached");
}

fn bom_table(a: &App) -> String {
    a.s.doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::Table(t) if t.kind == TableKind::Bom => Some(t.id.0.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn the_bom_setup_is_edited_in_the_inspector_and_saved_as_a_template() {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("bom.kdraft");
    let mut h = harness();
    h.run_steps(2);
    h.state_mut().open_at_start(board().to_path_buf());
    wait(&mut h, "document", |a| a.s.board().is_some());
    h.state_mut().s.save(Some(&doc)).unwrap();
    h.run_steps(2);

    // Select the BOM table: the Table section grows the BOM rows.
    let id = bom_table(h.state());
    let page = h
        .state()
        .s
        .doc()
        .pages
        .iter()
        .position(|p| {
            p.items
                .iter()
                .any(|i| i.id() == Some(&kdraft_doc::Id(id.clone())))
        })
        .unwrap();
    h.state_mut().cmd("page.select", json!({ "index": page }));
    h.state_mut().cmd("select.set", json!({ "ids": [id] }));
    h.run_steps(3);
    h.get_by_label(S::BOM_COLUMNS);
    h.get_by_label(S::BOM_VALUE_FROM);
    h.get_by_label(S::BOM_GROUP);
    h.get_by_label(S::BOM_FILTER);
    // The fields of the board's own parts are offered as columns.
    let cols = kdraft_render::table::bom_columns(&h.state().s.effective_bom());
    assert!(cols.contains(&"field:MPN".to_string()), "{cols:?}");

    // A filter chip: SMD only.
    h.get_by_label("SMD").click();
    h.run_steps(3);
    let t = h.state().s.doc().pages[page]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Table(x) if x.id.0 == id => Some(x.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(t.filter, vec!["mount=smd"]);
    // The grouping gained `mount`, marked as the filter's doing.
    h.get_by_label(S::BOM_GROUP_BY_FILTER);
    assert_eq!(
        kdraft_doc::bom_filter_group_keys(h.state().s.doc())
            .first()
            .map(|(k, _)| k.clone()),
        Some("mount".to_string())
    );

    // The value column from a field, by the dropdown's own name.
    h.state_mut().cmd(
        "document.set_bom_field",
        json!({ "column": "value", "field": "MPN" }),
    );
    h.run_steps(2);
    assert_eq!(
        h.state().s.doc().bom.mapping.value,
        kdraft_board::bom::FieldSource::Field("MPN".into())
    );

    // Saved as a template, and offered by name afterwards.
    h.state_mut()
        .cmd("bom.save_template", json!({ "name": "SMD", "table": id }));
    h.run_steps(3);
    assert_eq!(h.state().s.bom_setups.len(), 1);
    assert!(h.state().user.bom_setups().len() <= 1);
    h.get_by_label(S::BOM_TEMPLATE);
}

/// A board with many fields: the lists are searchable, and the search is
/// forgotten when the list closes.
#[test]
fn the_field_lists_can_be_searched() {
    let mut h = harness();
    h.run_steps(2);
    h.state_mut().open_at_start(board().to_path_buf());
    wait(&mut h, "document", |a| a.s.board().is_some());
    h.run_steps(2);
    let id = bom_table(h.state());
    let page = h
        .state()
        .s
        .doc()
        .pages
        .iter()
        .position(|p| {
            p.items
                .iter()
                .any(|i| i.id() == Some(&kdraft_doc::Id(id.clone())))
        })
        .unwrap();
    h.state_mut().cmd("page.select", json!({ "index": page }));
    h.state_mut().cmd("select.set", json!({ "ids": [id] }));
    h.run_steps(3);
    // The columns that can be added are behind a toggle with a count.
    h.get_by_label_contains(S::BOM_COLUMNS_MORE).click();
    h.run_steps(2);
    h.get_by_label("field:Part Number");
    h.get_by_label("field:Manufacturer");
    // Searching narrows, loosely: "part" finds Part Number.
    h.state_mut().bom_cols_search = "part".into();
    h.run_steps(2);
    h.get_by_label("field:Part Number");
    assert!(h.query_by_label("field:Manufacturer").is_none());
    assert!(kdraft_ui::ui_bom::field_matches(
        "field:Supplier Part Number 1",
        "part"
    ));
    assert!(kdraft_ui::ui_bom::field_matches(
        "field:Part Number",
        "PART_NUMBER"
    ));
    assert!(!kdraft_ui::ui_bom::field_matches("field:MPN", "part"));
    // Closing the list forgets the search.
    h.get_by_label(S::BOM_COLUMNS_FEWER).click();
    h.run_steps(2);
    assert!(h.state().bom_cols_search.is_empty());
}

/// The Table section offers the split where the user is already looking.
#[test]
fn a_bom_table_is_split_from_the_inspector() {
    let mut h = harness();
    h.run_steps(2);
    h.state_mut().open_at_start(board().to_path_buf());
    wait(&mut h, "document", |a| a.s.board().is_some());
    h.run_steps(2);
    let id = bom_table(h.state());
    let page = h
        .state()
        .s
        .doc()
        .pages
        .iter()
        .position(|p| {
            p.items
                .iter()
                .any(|i| i.id() == Some(&kdraft_doc::Id(id.clone())))
        })
        .unwrap();
    h.state_mut().cmd("page.select", json!({ "index": page }));
    h.state_mut().cmd("select.set", json!({ "ids": [id] }));
    h.run_steps(3);
    h.get_by_label(S::BOM_ROWS_LABEL);
    let pages = h.state().s.doc().pages.len();
    h.get_by_label(S::BOM_SPLIT).click();
    h.run_steps(3);
    // A continuation table exists, ends the table, and is selected.
    let tables: Vec<kdraft_doc::Table> = h
        .state()
        .s
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|i| match i {
            Item::Table(t) if t.kind == TableKind::Bom => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 2);
    assert!(tables
        .iter()
        .any(|t| t.rows.is_some_and(|(_, n)| n == kdraft_doc::ROWS_REST)));
    assert!(h.state().s.doc().pages.len() >= pages);
    // And shown whole again.
    h.get_by_label(S::BOM_ROWS_ALL).click();
    h.run_steps(2);
}

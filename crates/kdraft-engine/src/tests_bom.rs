//! The BOM the user shapes: which field fills a column, what the lines
//! are grouped by, which columns a table shows under which headings,
//! which lines it shows, and setups saved as templates.

use serde_json::json;

use kdraft_doc::{Item, TableKind};

use crate::{Registry, Session};

fn board() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-bom.kicad_pcb")
}

/// A session with one page holding two BOM tables.
fn two_tables() -> (Registry, Session, String, String) {
    let reg = Registry::new();
    let mut s = Session::new_for_board(&board(), None).unwrap();
    // The default set already carries a BOM table; this test is about
    // two tables of its own, so the default one goes.
    let old: Vec<String> = bom_table_ids(&s);
    for id in old {
        reg.execute(&mut s, "item.remove", json!({ "ids": [id] }))
            .unwrap();
    }
    // A page of its own, so the default pages do not get in the way.
    reg.execute(&mut s, "page.add", json!({ "title": "BOM" }))
        .unwrap();
    let mut ids = Vec::new();
    for at in [[10.0, 20.0], [220.0, 20.0]] {
        let o = reg
            .execute(&mut s, "item.add_table", json!({ "kind": "bom", "at": at }))
            .unwrap();
        ids.push(o.created[0].clone());
    }
    let (a, b) = (ids[0].clone(), ids[1].clone());
    (reg, s, a, b)
}

fn bom_table_ids(s: &Session) -> Vec<String> {
    s.doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter_map(|i| match i {
            Item::Table(t) if t.kind == TableKind::Bom => Some(t.id.0.clone()),
            _ => None,
        })
        .collect()
}

/// Item numbers of the BOM as the document stores them, by reference.
fn numbers(s: &Session) -> std::collections::BTreeMap<String, usize> {
    let bom = s.effective_bom();
    let nums = kdraft_board::bom::number_lines(
        &bom.lines,
        &kdraft_doc::bom_numbers(s.doc(), bom.source.tag()),
    );
    bom.lines
        .iter()
        .zip(&nums)
        .flat_map(|(l, n)| l.refs.iter().map(move |r| (r.clone(), *n)))
        .collect()
}

#[test]
fn columns_are_chosen_renamed_and_kept_in_the_file() {
    let (reg, mut s, a, _) = two_tables();
    reg.execute(
        &mut s,
        "table.set_columns",
        json!({ "ids": [a], "columns": ["item", "qty", "refs", "field:MPN=PART NO", "mount"] }),
    )
    .unwrap();
    let t = s.doc().pages[s.current_page_index().unwrap()]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Table(t) if t.id.0 == a => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(t.columns.len(), 5);
    assert_eq!(t.columns[3].key, "field:MPN");
    assert_eq!(t.columns[3].title.as_deref(), Some("PART NO"));
    // Saved and read back.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.kdraft");
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(\"field:MPN\" \"PART NO\")"), "{text}");
    let o = Session::open(&p).unwrap();
    assert_eq!(bom_table_ids(&o).len(), 2);
    // Undo puts the columns back.
    s.undo().unwrap();
    let t = s.doc().pages[s.current_page_index().unwrap()]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Table(t) if t.id.0 == a => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    assert!(t.columns.is_empty());
}

#[test]
fn a_field_fills_the_value_column_and_the_lines_regroup() {
    let (reg, mut s, _, _) = two_tables();
    let before = s.effective_bom().lines.len();
    let out = reg
        .execute(
            &mut s,
            "document.set_bom_field",
            json!({ "column": "value", "field": "Part Number" }),
        )
        .unwrap();
    let after = s.effective_bom();
    assert!(
        after.lines.len() >= before,
        "parts that differ in part number are separate lines"
    );
    assert!(
        out.messages.iter().any(|m| m.contains("regrouped")),
        "{:?}",
        out.messages
    );
    let r1 = after
        .lines
        .iter()
        .find(|l| l.refs.contains(&"R1".to_string()))
        .unwrap();
    assert_eq!(r1.value, "PN-10K-0603");
    // `own` pins it to the board's own value, whatever it holds.
    reg.execute(
        &mut s,
        "document.set_bom_field",
        json!({ "column": "value", "field": "own" }),
    )
    .unwrap();
    let r1 = s.effective_bom();
    let r1 = r1
        .lines
        .iter()
        .find(|l| l.refs.contains(&"R1".to_string()))
        .unwrap();
    assert_eq!(r1.value, "10k");
    // Written as a field node, read back the same.
    reg.execute(
        &mut s,
        "document.set_bom_field",
        json!({ "column": "value", "field": "MPN" }),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.kdraft");
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(field \"MPN\")"), "{text}");
    let o = Session::open(&p).unwrap();
    assert_eq!(
        o.doc().bom.mapping.value,
        kdraft_board::bom::FieldSource::Field("MPN".into())
    );
    s.undo().unwrap();
    assert_eq!(
        s.doc().bom.mapping.value,
        kdraft_board::bom::FieldSource::Own
    );
}

#[test]
fn grouping_is_the_users_and_item_numbers_follow_as_far_as_they_can() {
    let (reg, mut s, _, _) = two_tables();
    // Number the BOM as it stands, then regroup under those numbers.
    reg.execute(&mut s, "bom.renumber", json!({})).unwrap();
    let before = numbers(&s);
    assert!(before.contains_key("R1"));
    let out = reg
        .execute(
            &mut s,
            "document.set_bom_group",
            json!({ "group": ["value"] }),
        )
        .unwrap();
    assert!(
        out.messages.iter().any(|m| m.contains("carried over")),
        "{:?}",
        out.messages
    );
    let after = numbers(&s);
    // R1 and R2 were one line and stay one: same number as before.
    assert_eq!(after.get("R1"), before.get("R1"));
    assert_eq!(after.get("R1"), after.get("R2"));
    // Nothing is numbered twice.
    let mut v: Vec<usize> = after.values().copied().collect();
    v.sort_unstable();
    v.dedup();
    assert!(v.len() <= s.effective_bom().lines.len());
    // No grouping at all: one line per part.
    reg.execute(&mut s, "document.set_bom_group", json!({ "group": [] }))
        .unwrap();
    assert_eq!(s.effective_bom().lines.len(), 11);
    // Back to kdraft's own grouping.
    reg.execute(
        &mut s,
        "document.set_bom_group",
        json!({ "group": serde_json::Value::Null }),
    )
    .unwrap();
    assert!(s.doc().bom.mapping.group.is_none());
    // What cannot group is refused.
    assert!(reg
        .execute(
            &mut s,
            "document.set_bom_group",
            json!({ "group": ["qty"] })
        )
        .is_err());
}

#[test]
fn two_tables_split_smd_and_through_hole_and_share_their_numbers() {
    let (reg, mut s, a, b) = two_tables();
    let out = reg
        .execute(
            &mut s,
            "table.set_filter",
            json!({ "ids": [a], "filter": ["mount=smd"] }),
        )
        .unwrap();
    // The grouping gained `mount`, and said so.
    assert!(
        out.messages.iter().any(|m| m.contains("grouped by mount")),
        "{:?}",
        out.messages
    );
    reg.execute(
        &mut s,
        "table.set_filter",
        json!({ "ids": [b], "filter": ["mount=through_hole"] }),
    )
    .unwrap();
    let bom = s.effective_bom();
    let smd = kdraft_render::table::bom_rows(&bom, &["mount=smd".to_string()]);
    let tht = kdraft_render::table::bom_rows(&bom, &["mount=through_hole".to_string()]);
    assert!(!smd.is_empty() && !tht.is_empty());
    assert_eq!(smd.len() + tht.len(), bom.lines.len());
    // One part, one item number, whichever table shows it.
    let n = numbers(&s);
    assert_ne!(n.get("R1"), n.get("J1"));
    assert_eq!(n.get("J1"), n.get("J2"));
    // Hiding the DNP parts leaves them out of every table: a finding.
    reg.execute(
        &mut s,
        "table.set_filter",
        json!({ "ids": [a], "filter": ["mount=smd", "dnp=no"] }),
    )
    .unwrap();
    let r = crate::check::check(&mut s);
    let codes: Vec<&str> = r.findings.iter().map(|f| f.code).collect();
    assert!(codes.contains(&"bom-filtered-out"), "{codes:?}");
    assert!(codes.contains(&"bom-grouping"), "{codes:?}");
    // A condition that cannot be one is refused.
    assert!(reg
        .execute(
            &mut s,
            "table.set_filter",
            json!({ "ids": [a], "filter": ["mount"] })
        )
        .is_err());
    assert!(reg
        .execute(
            &mut s,
            "table.set_filter",
            json!({ "ids": [a], "filter": ["qty=2"] })
        )
        .is_err());
}

#[test]
fn a_setup_is_saved_applied_renamed_and_deleted() {
    let (reg, mut s, a, b) = two_tables();
    reg.execute(
        &mut s,
        "table.set_columns",
        json!({ "ids": [a], "columns": ["item", "qty", "refs", "field:MPN=PART NO"] }),
    )
    .unwrap();
    reg.execute(
        &mut s,
        "table.set_filter",
        json!({ "ids": [a], "filter": ["mount=smd"] }),
    )
    .unwrap();
    reg.execute(
        &mut s,
        "document.set_bom_field",
        json!({ "column": "value", "field": "MPN" }),
    )
    .unwrap();
    reg.execute(
        &mut s,
        "bom.save_template",
        json!({ "name": "SMD", "table": a }),
    )
    .unwrap();
    assert_eq!(s.bom_setups.len(), 1);
    assert!(s.bom_setup_names().contains(&"SMD".to_string()));
    assert_eq!(s.doc().bom.name.as_deref(), Some("SMD"));
    // Applied to the other table: same columns, same filter.
    reg.execute(
        &mut s,
        "bom.apply_template",
        json!({ "name": "SMD", "ids": [b] }),
    )
    .unwrap();
    let t = s
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::Table(t) if t.id.0 == b => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(t.columns.last().unwrap().title.as_deref(), Some("PART NO"));
    assert_eq!(t.filter, vec!["mount=smd"]);
    // Renamed, then deleted; the built-in name is not for the taking.
    assert!(reg
        .execute(&mut s, "bom.save_template", json!({ "name": "kdraft" }))
        .is_err());
    reg.execute(
        &mut s,
        "bom.rename_template",
        json!({ "name": "SMD", "to": "SMD only" }),
    )
    .unwrap();
    assert_eq!(s.doc().bom.name.as_deref(), Some("SMD only"));
    assert!(reg
        .execute(&mut s, "bom.apply_template", json!({ "name": "SMD" }))
        .is_err());
    // kdraft's own setup is a template like any other.
    reg.execute(&mut s, "bom.apply_template", json!({ "name": "kdraft" }))
        .unwrap();
    assert!(s.doc().bom.mapping.is_default());
    reg.execute(&mut s, "bom.delete_template", json!({ "name": "SMD only" }))
        .unwrap();
    assert!(s.bom_setups.is_empty());
    assert!(s.bom_setups_rev >= 3);
}

#[test]
fn the_document_sets_the_columns_a_table_does_not() {
    let (reg, mut s, a, _) = two_tables();
    reg.execute(
        &mut s,
        "document.set_bom_columns",
        json!({ "columns": ["item", "qty", "value=PART"] }),
    )
    .unwrap();
    let bom = s.effective_bom();
    let t = s
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::Table(t) if t.id.0 == a => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    let cols = kdraft_render::table::bom_columns_of(&t, s.doc(), &bom);
    assert_eq!(
        cols.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
        ["item", "qty", "value"]
    );
    assert_eq!(cols[2].title.as_deref(), Some("PART"));
}

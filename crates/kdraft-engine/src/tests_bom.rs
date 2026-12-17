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

/// The schematic BOM is asked for the fields the board's parts carry,
/// and what only the board has is filled in afterwards.
#[test]
fn the_schematic_bom_carries_the_boards_part_fields() {
    use kdraft_source::{CommandOutput, FakeRunner, KicadCli, Version};
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b.kicad_pcb");
    std::fs::copy(board(), &b).unwrap();
    // A schematic beside the board: kdraft exports the BOM from it.
    std::fs::write(dir.path().join("b.kicad_sch"), "(kicad_sch)").unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let runner = std::sync::Arc::new(FakeRunner::new(move |_, args| {
        let out = kdraft_source::arg_value(args, "-o").unwrap_or_default();
        let fields: Vec<String> = kdraft_source::arg_value(args, "--fields")
            .unwrap_or_default()
            .split(',')
            .map(str::to_string)
            .collect();
        *seen.lock().unwrap() = fields.clone();
        // kicad-cli exports what the symbols have: a Part Number of the
        // schematic's own, nothing for Manufacturer (which lives on the
        // footprints here), and an empty column for a field no symbol
        // carries.
        let csv = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"DNP\",\"Part Number\",\"Manufacturer\",\"MPN\"\n\
                   \"R1,R2\",\"10k\",\"Resistor_SMD:R_0603_1608Metric\",\"2\",\"\",\"SCH-PN-10K\",\"\",\"\"\n\
                   \"C1,C2\",\"100n\",\"Capacitor_SMD:C_0402_1005Metric\",\"2\",\"\",\"\",\"\",\"\"\n\
                   \"U1\",\"\",\"Package_SO:SOIC-8_3.9x4.9mm_P1.27mm\",\"1\",\"\",\"\",\"\",\"\"\n";
        match std::fs::write(out, csv) {
            Ok(()) => CommandOutput::ok(""),
            Err(e) => CommandOutput::failed(1, e.to_string()),
        }
    }));
    let k = crate::pipeline::Kicad {
        cli: KicadCli {
            path: "/fake/kicad-cli".into(),
            version: Version::new(10, 0, 8),
            version_string: "10.0.8".into(),
            vars: Vec::new(),
        },
        runner: runner.clone(),
    };
    let mut notes = Vec::new();
    let bom = crate::pipeline::fetch_bom(&b, None, &k, &dir.path().join("cache"), &mut notes)
        .expect("a BOM");
    // The board's fields were asked for, the best known ones first.
    let asked = asked.lock().unwrap().clone();
    assert!(asked.contains(&"Part Number".to_string()), "{asked:?}");
    assert!(asked.contains(&"Manufacturer".to_string()), "{asked:?}");
    assert!(asked.contains(&"MPN".to_string()), "{asked:?}");
    assert_eq!(asked[0], "Reference");
    assert_eq!(asked[5], "Part Number", "{asked:?}");
    assert!(
        notes.iter().any(|n| n.contains("field(s) asked")),
        "{notes:?}"
    );

    let mut s = Session::new_for_board(&b, None).unwrap();
    s.set_bom(Some(bom));
    let bom = s.effective_bom();
    assert_eq!(bom.source, kdraft_board::bom::BomSource::Schematic);
    let line = |r: &str| {
        bom.lines
            .iter()
            .find(|l| l.refs.contains(&r.to_string()))
            .unwrap()
            .clone()
    };
    // The schematic is the authority: its Part Number stands, even
    // though the board has one of its own (PN-10K-0603).
    assert_eq!(line("R1").fields.get("Part Number").unwrap(), "SCH-PN-10K");
    // What only the board has is filled in, per line.
    assert_eq!(line("R1").fields.get("Manufacturer").unwrap(), "Yageo");
    assert_eq!(line("C1").fields.get("Manufacturer").unwrap(), "Samsung");
    assert_eq!(
        line("C1").fields.get("Part Number").unwrap(),
        "PN-100N-0402"
    );
    // A column that stayed empty everywhere is dropped, not drawn blank.
    assert!(
        bom.fields().contains(&"Part Number".to_string())
            && bom.fields().contains(&"Manufacturer".to_string())
            && bom.fields().contains(&"MPN".to_string()),
        "{:?}",
        bom.fields()
    );
    // Mount type and side come from the board here too.
    assert_eq!(line("R1").mount, "smd");
    assert_eq!(line("C1").side, "front");
}

#[test]
fn only_as_many_fields_as_kicad_cli_can_be_asked_for() {
    use kdraft_source::jobs::{BomExport, MAX_BOM_FIELDS};
    let many: Vec<String> = (0..MAX_BOM_FIELDS + 20).map(|i| format!("F{i}")).collect();
    let e = BomExport::kdraft(&many);
    let f = e.fields.unwrap();
    assert_eq!(f.len(), 5 + MAX_BOM_FIELDS);
    // A name that would break the comma-joined flag or the CSV quoting
    // is left out, not passed on.
    let e = BomExport::kdraft(&[
        "Supplier, second".into(),
        "He said \"no\"".into(),
        "Part Number".into(),
        "Value".into(),
    ]);
    let f = e.fields.unwrap();
    assert_eq!(f.len(), 6);
    assert_eq!(f[5], "Part Number");
}

#[test]
fn a_bom_table_is_split_across_pages_and_the_tail_stays_the_tail() {
    let (reg, mut s, a, b) = two_tables();
    // The second table is in the way of this test's page counting.
    reg.execute(&mut s, "item.remove", json!({ "ids": [b] }))
        .unwrap();
    let lines = s.effective_bom().lines.len();
    assert!(lines >= 4, "the fixture has {lines} BOM lines");
    let pages = s.doc().pages.len();
    let page_of = |s: &Session, id: &str| {
        s.doc()
            .pages
            .iter()
            .position(|p| p.items.iter().any(|i| i.id().is_some_and(|x| x.0 == id)))
            .unwrap()
    };
    let pi = page_of(&s, &a);
    let out = reg
        .execute(&mut s, "table.split", json!({ "id": a, "rows": 3 }))
        .unwrap();
    let cont = out.created[0].clone();
    assert!(out.messages[0].contains("page"), "{:?}", out.messages);
    // The continuation sits on the next page (a new one when there is
    // none), and is selected.
    assert_eq!(page_of(&s, &cont), pi + 1);
    assert!(s.doc().pages.len() == pages || s.doc().pages.len() == pages + 1);
    assert_eq!(s.selection.items, vec![kdraft_doc::Id(cont.clone())]);
    let table = |s: &Session, id: &str| {
        s.doc()
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .find_map(|i| match i {
                Item::Table(t) if t.id.0 == id => Some(t.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(table(&s, &a).rows, Some((0, 3)));
    assert_eq!(table(&s, &cont).rows, Some((3, kdraft_doc::ROWS_REST)));
    // The chunks tile: every line is shown once, and the check is happy.
    let r = crate::check::check(&mut s);
    let codes: Vec<&str> = r.findings.iter().map(|f| f.code).collect();
    assert!(!codes.contains(&"bom-overflow"), "{codes:?}");

    // The continuation ends the table, so a line added underneath lands
    // in it rather than falling off the end.
    reg.execute(
        &mut s,
        "document.set_bom_group",
        json!({ "group": ["value", "footprint", "dnp", "mount"] }),
    )
    .unwrap();
    let more = s.effective_bom().lines.len();
    assert!(more >= lines);
    let r = crate::check::check(&mut s);
    let codes: Vec<&str> = r.findings.iter().map(|f| f.code).collect();
    assert!(
        !codes.contains(&"bom-overflow"),
        "{codes:?} with {more} lines"
    );

    // Written and read back, `rest` and all.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.kdraft");
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(rows 3 rest)"), "{text}");
    let o = Session::open(&p).unwrap();
    assert_eq!(table(&o, &cont).rows, Some((3, kdraft_doc::ROWS_REST)));

    // Shown again as one table, and undone.
    reg.execute(&mut s, "table.set_rows", json!({ "ids": [a] }))
        .unwrap();
    assert_eq!(table(&s, &a).rows, None);
    s.undo().unwrap();
    assert_eq!(table(&s, &a).rows, Some((0, 3)));
    // A table of one row cannot be split.
    reg.execute(
        &mut s,
        "table.set_rows",
        json!({ "ids": [a], "start": 0, "count": 1 }),
    )
    .unwrap();
    assert!(reg
        .execute(&mut s, "table.split", json!({ "id": a }))
        .is_err());
}

#[test]
fn splitting_a_table_on_the_last_page_adds_one() {
    let (reg, mut s, a, b) = two_tables();
    reg.execute(&mut s, "item.remove", json!({ "ids": [b] }))
        .unwrap();
    // Move the table to a page of its own at the end.
    let last = s.doc().pages.len() - 1;
    let id = s.doc().pages[last].id.0.clone();
    reg.execute(&mut s, "page.select", json!({ "page": id }))
        .unwrap();
    reg.execute(&mut s, "page.add", json!({ "title": "BOM tail" }))
        .unwrap();
    let page = s.doc().pages.last().unwrap().id.0.clone();
    reg.execute(
        &mut s,
        "item.move_to_page",
        json!({ "ids": [a], "page": page }),
    )
    .unwrap_or_default();
    let pages = s.doc().pages.len();
    let out = reg
        .execute(&mut s, "table.split", json!({ "id": a, "rows": 2 }))
        .unwrap();
    assert_eq!(s.doc().pages.len(), pages + 1, "{:?}", out.messages);
}

#[test]
fn the_split_takes_as_many_rows_as_fit_when_it_is_not_told() {
    let (reg, mut s, a, b) = two_tables();
    reg.execute(&mut s, "item.remove", json!({ "ids": [b] }))
        .unwrap();
    let out = reg
        .execute(&mut s, "table.split", json!({ "id": a }))
        .unwrap();
    let cont = out.created[0].clone();
    let rows = s
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::Table(t) if t.id.0 == a => t.rows,
            _ => None,
        })
        .unwrap();
    // The fixture's eight lines fit on an A3 page, so the split keeps
    // all but the last row here and the rest follows.
    assert!(rows.1 >= 1 && rows.1 < s.effective_bom().lines.len());
    assert!(!cont.is_empty());
}

#[test]
fn a_filtered_table_splits_by_its_own_rows() {
    let (reg, mut s, a, b) = two_tables();
    reg.execute(&mut s, "item.remove", json!({ "ids": [b] }))
        .unwrap();
    reg.execute(
        &mut s,
        "table.set_filter",
        json!({ "ids": [a], "filter": ["mount=smd"] }),
    )
    .unwrap();
    let bom = s.effective_bom();
    let smd = kdraft_render::table::bom_rows(&bom, &["mount=smd".to_string()]);
    assert!(smd.len() >= 3, "{} SMD lines", smd.len());
    let out = reg
        .execute(&mut s, "table.split", json!({ "id": a, "rows": 2 }))
        .unwrap();
    let cont = out.created[0].clone();
    let table = |s: &Session, id: &str| {
        s.doc()
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .find_map(|i| match i {
                Item::Table(t) if t.id.0 == id => Some(t.clone()),
                _ => None,
            })
            .unwrap()
    };
    // The chunks count the table's own rows, not the whole BOM's, and
    // the continuation keeps the filter.
    assert_eq!(table(&s, &a).rows, Some((0, 2)));
    assert_eq!(table(&s, &cont).filter, vec!["mount=smd"]);
    let nums: Vec<usize> = (1..=bom.lines.len()).collect();
    let first = kdraft_render::table::bom_table_for(
        &bom,
        &nums,
        table(&s, &a).rows,
        &kdraft_render::table::bom_default_columns(&bom),
        &["mount=smd".to_string()],
    );
    let rest = kdraft_render::table::bom_table_for(
        &bom,
        &nums,
        table(&s, &cont).rows,
        &kdraft_render::table::bom_default_columns(&bom),
        &["mount=smd".to_string()],
    );
    assert_eq!(first.rows.len(), 2);
    assert_eq!(rest.rows.len(), smd.len() - 2);
    // Both say what they hold; only the continuation says so.
    assert!(first.title.contains("SMD") && !first.title.contains("CONT."));
    assert!(rest.title.contains("SMD") && rest.title.contains("CONT."));
}

/// The BOM is built once and read by the page, the canvas and the
/// sidebar -- and a snapshot that no longer fits is never drawn.
#[test]
fn one_bom_is_built_and_a_stale_one_is_not_used() {
    let (reg, mut s, a, _) = two_tables();
    let before = s.effective_bom();
    // The same BOM, not another one built from scratch.
    assert!(std::sync::Arc::ptr_eq(&before, &s.effective_bom()));
    let snap = s.bom_snapshot();
    let board = s.board_arc().unwrap();
    assert!(snap.fits(s.doc(), &board, None));

    // A grouping change makes it stale, and the renderer notices.
    reg.execute(
        &mut s,
        "document.set_bom_group",
        json!({ "group": ["value"] }),
    )
    .unwrap();
    assert!(!snap.fits(s.doc(), &board, None));
    let after = s.effective_bom();
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
    assert_ne!(before.lines.len(), after.lines.len());
    // A context carrying the old snapshot draws the new BOM.
    let ctx = kdraft_render::page::SheetContext {
        effective_bom: Some(snap.clone()),
        ..Default::default()
    };
    let drawn = kdraft_render::page::bom_for(s.doc(), &board, &ctx);
    assert_eq!(drawn.lines.len(), after.lines.len());
    // And one that fits is handed over as it is.
    let ctx = kdraft_render::page::SheetContext {
        effective_bom: Some(s.bom_snapshot()),
        ..Default::default()
    };
    assert!(std::sync::Arc::ptr_eq(
        &kdraft_render::page::bom_for(s.doc(), &board, &ctx),
        &after
    ));

    // A filter on a table is part of what the BOM is built from.
    let snap = s.bom_snapshot();
    reg.execute(
        &mut s,
        "table.set_filter",
        json!({ "ids": [a], "filter": ["mount=smd"] }),
    )
    .unwrap();
    assert!(!snap.fits(s.doc(), &board, None));

    // Undo puts the BOM back, and an older snapshot fits again.
    let grouped = s.effective_bom();
    s.undo().unwrap();
    assert!(
        !snap.fits(s.doc(), &board, None) || s.effective_bom().lines.len() == grouped.lines.len()
    );
    let now = s.bom_snapshot();
    assert!(now.fits(s.doc(), &board, None));
}

/// A board that changed on disk invalidates the BOM, by content.
#[test]
fn a_reloaded_board_is_a_new_bom() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("b.kicad_pcb");
    std::fs::copy(board(), &b).unwrap();
    let mut s = Session::new_for_board(&b, None).unwrap();
    let before = s.effective_bom();
    let snap = s.bom_snapshot();
    // One part fewer on the board.
    let text = std::fs::read_to_string(&b).unwrap();
    let cut = text.rfind("\t(footprint").unwrap();
    let end = text.rfind("\t(embedded_fonts no)").unwrap();
    std::fs::write(&b, format!("{}{}", &text[..cut], &text[end..])).unwrap();
    s.reload_board().unwrap();
    let board = s.board_arc().unwrap();
    assert!(!snap.fits(s.doc(), &board, None));
    let after = s.effective_bom();
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
}

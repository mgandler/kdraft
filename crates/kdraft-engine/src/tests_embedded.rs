//! Drawing sheets carried inside the board: a board handed over alone
//! uses its own sheet, overrides name one with `kicad-embed://`, the
//! sheet is drawn, and kicad-cli is given a real file for it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::{Registry, Session};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/embedded")
        .join(name)
}

/// A session for one of the embedded fixtures, copied into `dir`.
fn session(dir: &std::path::Path, board: &str) -> Session {
    let b = dir.join("b.kicad_pcb");
    std::fs::copy(fixture(board), &b).unwrap();
    Session::new_for_board(&b, Some(&dir.join("d.kdraft"))).unwrap()
}

/// The texts the page's sheet draws.
fn sheet_texts(s: &mut Session) -> Vec<String> {
    let (wks, _, msg) = s.sheet_for_page(0);
    assert_eq!(msg, None, "the sheet was not loaded");
    let spec = kdraft_sheet::PageSpec {
        width: 420.0,
        height: 297.0,
        page_number: 1,
    };
    wks.resolve(&spec, &kdraft_sheet::TextVars::new())
        .texts
        .iter()
        .map(|t| t.text.clone())
        .collect()
}

#[test]
fn a_board_with_one_embedded_sheet_uses_it() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path(), "one-sheet.kicad_pcb");
    let (_, origin, msg) = s.sheet_for_page(0);
    assert_eq!(origin, kdraft_sheet::SheetOrigin::Board);
    assert_eq!(msg, None);
    assert!(
        sheet_texts(&mut s).iter().any(|x| x == "EMBEDDED SHEET A"),
        "{:?}",
        sheet_texts(&mut s)
    );
    // Nothing is written into the document for it: the board decides.
    assert_eq!(s.doc().sheet, None);
}

#[test]
fn several_embedded_sheets_need_a_name() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path(), "many-files.kicad_pcb");
    // Nothing chooses: KiCad's default, no warning.
    let (_, origin, msg) = s.sheet_for_page(0);
    assert_eq!((origin, msg), (kdraft_sheet::SheetOrigin::Default, None));
    let r = Registry::new();
    // The document names one.
    r.execute(
        &mut s,
        "document.set_sheet",
        json!({ "sheet": "kicad-embed://sheet-b.kicad_wks" }),
    )
    .unwrap();
    let (_, origin, msg) = s.sheet_for_page(0);
    assert_eq!((origin, msg), (kdraft_sheet::SheetOrigin::Document, None));
    assert!(sheet_texts(&mut s).iter().any(|x| x == "EMBEDDED SHEET B"));
    // A page override wins.
    let page = s.doc().pages[0].id.0.clone();
    r.execute(
        &mut s,
        "page.set_sheet",
        json!({ "page": page, "sheet": "kicad-embed://sheet-a.kicad_wks" }),
    )
    .unwrap();
    assert!(sheet_texts(&mut s).iter().any(|x| x == "EMBEDDED SHEET A"));
    // `embedded` with several: the sheet is not loaded, and the message
    // lists the names.
    r.execute(
        &mut s,
        "page.set_sheet",
        json!({ "page": page, "sheet": "embedded" }),
    )
    .unwrap();
    let (_, origin, msg) = s.sheet_for_page(0);
    let msg = msg.unwrap_or_default();
    assert!(
        msg.contains("sheet-a.kicad_wks, sheet-b.kicad_wks"),
        "{msg}"
    );
    assert_eq!(origin, kdraft_sheet::SheetOrigin::Default);
    // Undo takes the overrides back, one step at a time.
    for _ in 0..3 {
        assert!(s.undo().is_some());
    }
    assert_eq!(s.doc().sheet, None);
    assert!(s.doc().pages[0].sheet.is_none());
}

#[test]
fn the_setting_round_trips_through_the_file() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path(), "many-files.kicad_pcb");
    let r = Registry::new();
    r.execute(
        &mut s,
        "document.set_sheet",
        json!({ "sheet": "kicad-embed://sheet-b.kicad_wks" }),
    )
    .unwrap();
    let page = s.doc().pages[0].id.0.clone();
    r.execute(
        &mut s,
        "page.set_sheet",
        json!({ "page": page, "sheet": "embedded" }),
    )
    .unwrap();
    let text = s.doc().to_text().unwrap();
    assert!(text.contains("kicad-embed://sheet-b.kicad_wks"), "{text}");
    let back = kdraft_doc::Document::parse(&text).unwrap();
    assert_eq!(&back, s.doc());
    assert_eq!(
        back.sheet.as_deref(),
        Some("kicad-embed://sheet-b.kicad_wks")
    );
    assert_eq!(back.pages[0].sheet.as_deref(), Some("embedded"));
}

#[test]
fn a_damaged_embedded_sheet_falls_back_with_a_message() {
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path(), "damaged.kicad_pcb");
    let r = Registry::new();
    r.execute(
        &mut s,
        "document.set_sheet",
        json!({ "sheet": "kicad-embed://bad-zstd.kicad_wks" }),
    )
    .unwrap();
    let (wks, origin, msg) = s.sheet_for_page(0);
    assert_eq!(origin, kdraft_sheet::SheetOrigin::Default);
    let msg = msg.unwrap_or_default();
    assert!(msg.contains("bad-zstd.kicad_wks"), "{msg}");
    // The default sheet is used, so the page still draws.
    assert_eq!(wks.version, kdraft_sheet::default_sheet().unwrap().version);
    // The reason is told once, not once per page of the document.
    assert!(s.doc().pages.len() > 1);
    for i in 0..s.doc().pages.len() {
        let (_, origin, again) = s.sheet_for_page(i);
        assert_eq!((origin, again), (kdraft_sheet::SheetOrigin::Default, None));
    }
    // It names the sheet in plain words, not as a Rust value.
    assert!(
        msg.starts_with("drawing sheet bad-zstd.kicad_wks (embedded in the board)"),
        "{msg}"
    );
}

#[test]
fn kicad_cli_is_given_the_sheet_as_a_file() {
    use kdraft_source::{CommandOutput, FakeRunner, KicadCli, Version};
    let t = tempfile::tempdir().unwrap();
    let mut s = session(t.path(), "one-sheet.kicad_pcb");
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen2 = Arc::clone(&seen);
    let runner = Arc::new(FakeRunner::new(move |_, args| {
        if let Ok(mut g) = seen2.lock() {
            g.push(args.join(" "));
        }
        let out = kdraft_source::arg_value(args, "-o").unwrap_or_default();
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"420mm\" height=\"297mm\" \
                   viewBox=\"0 0 420 297\"><g/></svg>";
        match std::fs::write(out, svg) {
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
        runner,
    };
    let cache = t.path().join("cache");
    let mut notes = Vec::new();
    let out = crate::pipeline::kicad_sheets(&mut s, &k, &cache, &mut notes).unwrap();
    assert_eq!(out.len(), s.doc().pages.len());
    // One note is expected (KiCad's page numbering), none about sheets.
    assert!(!notes.iter().any(|n| n.contains("embedded")), "{notes:?}");
    let calls = seen.lock().unwrap().clone();
    let arg = calls
        .iter()
        .find_map(|c| {
            c.split(" --drawing-sheet ")
                .nth(1)
                .map(|r| r.split(' ').next().unwrap_or_default().to_string())
        })
        .expect("a --drawing-sheet argument");
    // The file kicad-cli was given is the embedded sheet, written into
    // the cache under the board's name for it.
    let p = PathBuf::from(&arg);
    assert!(p.starts_with(&cache), "{arg}");
    assert_eq!(p.file_name().unwrap(), "sheet-a.kicad_wks");
    let written = std::fs::read_to_string(&p).unwrap();
    assert_eq!(
        written,
        std::fs::read_to_string(fixture("sheet-a.kicad_wks")).unwrap()
    );
    // Asking again writes nothing new: the cache entry is keyed by the
    // contents.
    let before = std::fs::read_dir(p.parent().unwrap()).unwrap().count();
    let _ = crate::pipeline::kicad_sheets(&mut s, &k, &cache, &mut notes).unwrap();
    assert_eq!(
        std::fs::read_dir(p.parent().unwrap()).unwrap().count(),
        before
    );
}

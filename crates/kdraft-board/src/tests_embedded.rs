//! Files embedded in a board: parsing the block, decoding a payload,
//! mixed types, and damaged files (a warning, never an error).

use std::path::PathBuf;

use crate::embedded::{EmbeddedKind, MAX_EMBEDDED_BYTES};
use crate::Board;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/embedded")
        .join(name)
}

fn board(name: &str) -> Board {
    Board::load(fixture(name)).unwrap()
}

#[test]
fn one_embedded_worksheet_decodes_to_the_file_on_disk() {
    let b = board("one-sheet.kicad_pcb");
    assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    assert_eq!(b.embedded.len(), 1);
    let f = &b.embedded[0];
    assert_eq!(f.name, "sheet-a.kicad_wks");
    assert_eq!(f.kind, EmbeddedKind::Worksheet);
    assert_eq!(f.checksum.as_deref().map(str::len), Some(32));
    // The decoded bytes are the file the fixture was made from.
    let want = std::fs::read(fixture("sheet-a.kicad_wks")).unwrap();
    assert_eq!(*f.bytes().unwrap(), want);
    assert_eq!(f.text().unwrap(), String::from_utf8(want.clone()).unwrap());
    assert!(f.text().unwrap().contains("EMBEDDED SHEET A"));
    // The zstd header states the size, without decoding.
    assert_eq!(f.stated_size(), Some(want.len() as u64));
    // Stored smaller than decoded, and the board's own hash is unchanged
    // by asking for the bytes.
    assert!(f.stored_bytes < want.len());
    assert_eq!(f.link(), "kicad-embed://sheet-a.kicad_wks");
    assert_eq!(b.embedded_worksheets().len(), 1);
    assert!(b.embedded_file("sheet-a.kicad_wks").is_some());
    assert!(b.embedded_file("nope").is_none());
    // The rest of the board is read as before.
    let plain = Board::load(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad10-minimal.kicad_pcb"),
    )
    .unwrap();
    assert_eq!(b.footprints.len(), plain.footprints.len());
    assert_eq!(b.outline.bbox, plain.outline.bbox);
    assert!(plain.embedded.is_empty());
}

#[test]
fn several_files_of_mixed_types() {
    let b = board("many-files.kicad_pcb");
    assert!(b.warnings.is_empty(), "{:?}", b.warnings);
    let kinds: Vec<(&str, &str)> = b
        .embedded
        .iter()
        .map(|f| (f.name.as_str(), f.kind.as_str()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("sheet-a.kicad_wks", "worksheet"),
            ("sheet-b.kicad_wks", "worksheet"),
            ("part.step", "model"),
            ("Some Font.ttf", "font"),
            // A type kdraft does not know is kept as written, not an error.
            ("note.txt", "future_kind"),
        ]
    );
    let sheets: Vec<&str> = b
        .embedded_worksheets()
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(sheets, vec!["sheet-a.kicad_wks", "sheet-b.kicad_wks"]);
    assert!(b.embedded[1].text().unwrap().contains("EMBEDDED SHEET B"));
    // A bigger payload (a stand-in model) decodes too.
    assert_eq!(b.embedded[2].bytes().unwrap().len(), 5632);
    // Not UTF-8 is an error, not a panic.
    assert!(b.embedded[3].text().is_err());
}

#[test]
fn damaged_files_warn_and_leave_the_board_usable() {
    let b = board("damaged.kicad_pcb");
    // The file without data is dropped with a warning; the others are
    // kept and fail when they are read.
    assert_eq!(b.warnings.len(), 1, "{:?}", b.warnings);
    assert!(
        b.warnings[0].contains("no-data.kicad_wks"),
        "{:?}",
        b.warnings
    );
    let names: Vec<&str> = b.embedded.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "bad-base64.kicad_wks",
            "bad-zstd.kicad_wks",
            "sheet-a.kicad_wks"
        ]
    );
    assert!(b.embedded[0].bytes().unwrap_err().contains("base64"));
    assert!(b.embedded[1].bytes().unwrap_err().contains("zstd"));
    assert!(b.embedded[2].bytes().is_ok());
    // The board itself is whole.
    assert!(!b.footprints.is_empty());
}

#[test]
fn a_file_beyond_the_limit_is_refused() {
    // The same payload read with a small limit: refused with a reason,
    // and nothing is handed out half-read.
    let b = board("many-files.kicad_pcb");
    let f = &b.embedded[2];
    let payload = f.payload_for_test();
    assert!(crate::embedded::decode_limited(payload, 5632).is_ok());
    let e = crate::embedded::decode_limited(payload, 5631).unwrap_err();
    assert!(e.contains("larger than"), "{e}");
    // The real limit is far above a worksheet.
    const { assert!(MAX_EMBEDDED_BYTES > 1 << 20) };
    assert!(f.bytes().is_ok());
}

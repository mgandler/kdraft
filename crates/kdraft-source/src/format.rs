//! Board source formats: a `.kicad_pcb` file or an ODB++ job (folder or
//! archive). One place decides what a path is, how to read it, how to
//! tell that it changed, and what it can provide ([`Capabilities`]), so
//! the engine and the editor never test for a format themselves.

use std::path::Path;

use kdraft_board::{Board, BoardHash};
pub use kdraft_doc::BoardFormat;

use crate::error::SourceError;

/// What a board source can provide beyond the board model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// kicad-cli can plot its layers (plotted views, drawing sheets drawn
    /// by KiCad) and render 3D pictures.
    pub kicad_cli: bool,
    /// A schematic next to it can give the BOM.
    pub schematic_bom: bool,
    /// A KiCad project file (drawing sheet, text variables, net classes).
    pub project: bool,
    /// Checks that only apply to KiCad boards (kicad-cli version, plots).
    pub kicad_checks: bool,
}

impl Capabilities {
    pub fn of(format: &BoardFormat) -> Capabilities {
        let kicad = !format.is_odb();
        Capabilities {
            kicad_cli: kicad,
            schematic_bom: kicad,
            project: kicad,
            kicad_checks: kicad,
        }
    }
}

/// Why something KiCad-specific is not available for `format`; `None`
/// when it is.
pub fn unavailable_reason(format: &BoardFormat) -> Option<&'static str> {
    match format {
        BoardFormat::Kicad => None,
        BoardFormat::Odb { .. } => {
            Some("not available for ODB++ jobs (they carry no KiCad board for kicad-cli)")
        }
    }
}

/// The format of the board source at `path`: an ODB++ job (folder with
/// `matrix/matrix`, or an archive holding one) or a KiCad board.
pub fn detect_format(path: &Path) -> BoardFormat {
    if kdraft_odb::is_job(path) {
        BoardFormat::Odb {
            step: None,
            outline: None,
        }
    } else {
        BoardFormat::Kicad
    }
}

/// Reads the board model. For ODB++ the step is the format's step, else
/// the job's obvious board step ([`kdraft_odb::OdbError::ChooseStep`] when
/// there is none).
pub fn load_board(path: &Path, format: &BoardFormat) -> Result<Board, SourceError> {
    match format {
        BoardFormat::Kicad => Ok(Board::load(path)?),
        BoardFormat::Odb { step, outline } => {
            Ok(kdraft_odb::load_board_with(path, step.as_deref(), outline.as_deref())?.0)
        }
    }
}

/// Content hash used to notice changes: the file's for a KiCad board, the
/// archive's or the folder's for a job. Equal to [`Board::hash`] of the
/// model read from the same content.
pub fn fingerprint(path: &Path, format: &BoardFormat) -> Result<BoardHash, SourceError> {
    match format {
        BoardFormat::Kicad => {
            let b = std::fs::read(path).map_err(|e| SourceError::io("reading", path, e))?;
            Ok(BoardHash::of(&b))
        }
        BoardFormat::Odb { .. } => Ok(BoardHash(kdraft_odb::fingerprint(path)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn detects_reads_and_fingerprints_both_formats() {
        let job = root().join("fixtures/odb/minimal");
        let f = detect_format(&job);
        assert_eq!(
            f,
            BoardFormat::Odb {
                step: None,
                outline: None,
            }
        );
        let b = load_board(&job, &f).unwrap();
        assert_eq!(b.footprints.len(), 4);
        assert_eq!(fingerprint(&job, &f).unwrap(), b.hash);
        assert!(!Capabilities::of(&f).kicad_cli);
        assert!(unavailable_reason(&f).is_some());
        let named = BoardFormat::Odb {
            step: Some("pcb".into()),
            outline: None,
        };
        assert_eq!(
            load_board(&job, &named)
                .unwrap()
                .origin
                .unwrap()
                .step
                .as_deref(),
            Some("PCB")
        );
        let e = load_board(
            &job,
            &BoardFormat::Odb {
                step: Some("nope".into()),
                outline: None,
            },
        )
        .unwrap_err();
        assert!(e.to_string().contains("no step nope"), "{e}");

        let pcb = root().join("fixtures/kicad10-minimal.kicad_pcb");
        let f = detect_format(&pcb);
        assert_eq!(f, BoardFormat::Kicad);
        let b = load_board(&pcb, &f).unwrap();
        assert_eq!(fingerprint(&pcb, &f).unwrap(), b.hash);
        assert!(Capabilities::of(&f).kicad_cli);
    }

    #[test]
    fn a_changed_job_folder_has_another_fingerprint() {
        let t = tempfile::tempdir().unwrap();
        let src = root().join("fixtures/odb/minimal");
        copy_dir(&src, t.path());
        let f = BoardFormat::Odb {
            step: None,
            outline: None,
        };
        let a = fingerprint(t.path(), &f).unwrap();
        let p = t.path().join("steps/pcb/layers/top/attrlist");
        std::fs::write(&p, "UNITS=MM\n.copper_weight=70\n").unwrap();
        assert_ne!(fingerprint(t.path(), &f).unwrap(), a);
    }

    fn copy_dir(from: &Path, to: &Path) {
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let d = to.join(e.file_name());
            if e.path().is_dir() {
                std::fs::create_dir_all(&d).unwrap();
                copy_dir(&e.path(), &d);
            } else {
                std::fs::copy(e.path(), d).unwrap();
            }
        }
    }
}

//! `misc/info` and `matrix/matrix`.

use serde::Serialize;

use crate::error::{OdbError, R};
use crate::text::{field, Structured, Units};

/// `misc/info`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Info {
    /// PRODUCT_MODEL_NAME or JOB_NAME.
    pub name: Option<String>,
    pub units: Option<Units>,
    pub version_major: Option<u32>,
    pub version_minor: Option<u32>,
    pub source: Option<String>,
    pub save_app: Option<String>,
    pub creation_date: Option<String>,
    pub save_date: Option<String>,
}

impl Info {
    pub fn parse(file: &str, text: &str) -> R<Info> {
        let s = Structured::parse(file, text)?;
        let opt = |k: &str| s.get(k).map(str::to_string).filter(|v| !v.is_empty());
        Ok(Info {
            name: opt("PRODUCT_MODEL_NAME").or_else(|| opt("JOB_NAME")),
            units: s.get("UNITS").and_then(Units::parse),
            version_major: s
                .get("ODB_VERSION_MAJOR")
                .and_then(|v| v.trim().parse().ok()),
            version_minor: s
                .get("ODB_VERSION_MINOR")
                .and_then(|v| v.trim().parse().ok()),
            source: opt("ODB_SOURCE"),
            save_app: opt("SAVE_APP"),
            creation_date: opt("CREATION_DATE"),
            save_date: opt("SAVE_DATE"),
        })
    }

    /// The product model's default units (imperial when not given).
    pub fn default_units(&self) -> Units {
        self.units.unwrap_or(Units::Inch)
    }

    pub fn version(&self) -> String {
        match (self.version_major, self.version_minor) {
            (Some(a), Some(b)) => format!("{a}.{b}"),
            (Some(a), None) => format!("{a}"),
            _ => "unknown".to_string(),
        }
    }
}

/// Layer type of the matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerType {
    Signal,
    PowerGround,
    Mixed,
    Dielectric,
    SolderMask,
    SolderPaste,
    SilkScreen,
    Drill,
    Rout,
    Document,
    Component,
    Mask,
    ConductivePaste,
    Other,
}

impl LayerType {
    pub fn parse(s: &str) -> LayerType {
        match s.trim().to_ascii_uppercase().as_str() {
            "SIGNAL" => LayerType::Signal,
            "POWER_GROUND" => LayerType::PowerGround,
            "MIXED" => LayerType::Mixed,
            "DIELECTRIC" => LayerType::Dielectric,
            "SOLDER_MASK" => LayerType::SolderMask,
            "SOLDER_PASTE" => LayerType::SolderPaste,
            "SILK_SCREEN" => LayerType::SilkScreen,
            "DRILL" => LayerType::Drill,
            "ROUT" => LayerType::Rout,
            "DOCUMENT" => LayerType::Document,
            "COMPONENT" => LayerType::Component,
            "MASK" => LayerType::Mask,
            "CONDUCTIVE_PASTE" => LayerType::ConductivePaste,
            _ => LayerType::Other,
        }
    }

    pub fn is_copper(self) -> bool {
        matches!(
            self,
            LayerType::Signal | LayerType::PowerGround | LayerType::Mixed
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LayerType::Signal => "SIGNAL",
            LayerType::PowerGround => "POWER_GROUND",
            LayerType::Mixed => "MIXED",
            LayerType::Dielectric => "DIELECTRIC",
            LayerType::SolderMask => "SOLDER_MASK",
            LayerType::SolderPaste => "SOLDER_PASTE",
            LayerType::SilkScreen => "SILK_SCREEN",
            LayerType::Drill => "DRILL",
            LayerType::Rout => "ROUT",
            LayerType::Document => "DOCUMENT",
            LayerType::Component => "COMPONENT",
            LayerType::Mask => "MASK",
            LayerType::ConductivePaste => "CONDUCTIVE_PASTE",
            LayerType::Other => "OTHER",
        }
    }
}

/// A matrix row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatrixLayer {
    pub row: i64,
    /// `BOARD` or `MISC`.
    pub board: bool,
    pub kind: LayerType,
    /// The type as written (for unknown types).
    pub type_name: String,
    pub name: String,
    pub negative: bool,
    /// Drill and rout span (layer names), empty for the whole board.
    pub start: Option<String>,
    pub end: Option<String>,
    pub add_type: Option<String>,
    pub dielectric_type: Option<String>,
    pub dielectric_name: Option<String>,
    pub flex: bool,
}

/// A matrix step column.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatrixStep {
    pub col: i64,
    pub name: String,
}

/// `matrix/matrix`: steps and layers in row order.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Matrix {
    pub steps: Vec<MatrixStep>,
    pub layers: Vec<MatrixLayer>,
}

impl Matrix {
    pub fn parse(file: &str, text: &str) -> R<Matrix> {
        let s = Structured::parse(file, text)?;
        let mut m = Matrix::default();
        for f in s.arrays("STEP") {
            let name = field(f, "NAME")
                .filter(|n| !n.is_empty())
                .ok_or_else(|| OdbError::file(file, "a STEP without NAME"))?;
            m.steps.push(MatrixStep {
                col: field(f, "COL").and_then(|v| v.parse().ok()).unwrap_or(0),
                name: name.to_string(),
            });
        }
        for f in s.arrays("LAYER") {
            let name = field(f, "NAME")
                .filter(|n| !n.is_empty())
                .ok_or_else(|| OdbError::file(file, "a LAYER without NAME"))?;
            let opt = |k: &str| field(f, k).filter(|v| !v.is_empty()).map(str::to_string);
            let t = field(f, "TYPE").unwrap_or("");
            m.layers.push(MatrixLayer {
                row: field(f, "ROW").and_then(|v| v.parse().ok()).unwrap_or(0),
                board: !field(f, "CONTEXT").is_some_and(|c| c.eq_ignore_ascii_case("MISC")),
                kind: LayerType::parse(t),
                type_name: t.to_string(),
                name: name.to_string(),
                negative: field(f, "POLARITY").is_some_and(|p| p.eq_ignore_ascii_case("NEGATIVE")),
                start: opt("START_NAME"),
                end: opt("END_NAME"),
                add_type: opt("ADD_TYPE"),
                dielectric_type: opt("DIELECTRIC_TYPE"),
                dielectric_name: opt("DIELECTRIC_NAME"),
                flex: field(f, "FORM").is_some_and(|v| v.eq_ignore_ascii_case("FLEX")),
            });
        }
        m.steps.sort_by_key(|s| s.col);
        m.layers.sort_by_key(|l| l.row);
        if m.steps.is_empty() {
            return Err(OdbError::file(file, "the matrix names no step"));
        }
        Ok(m)
    }

    pub fn layer(&self, name: &str) -> Option<&MatrixLayer> {
        self.layers
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(name))
    }

    /// Board copper layers, top to bottom.
    pub fn copper(&self) -> Vec<&MatrixLayer> {
        self.layers
            .iter()
            .filter(|l| l.board && l.kind.is_copper())
            .collect()
    }

    /// Index range in [`Matrix::copper`] that a drill or rout layer spans.
    pub fn span(&self, l: &MatrixLayer) -> Option<(usize, usize)> {
        let cu = self.copper();
        if cu.is_empty() {
            return None;
        }
        let ix = |n: &Option<String>| {
            n.as_ref()
                .and_then(|n| cu.iter().position(|c| c.name.eq_ignore_ascii_case(n)))
        };
        // A span may name non-copper board layers; map them to the nearest
        // copper layer by row.
        let near = |n: &Option<String>, top: bool| -> Option<usize> {
            let row = self.layer(n.as_deref()?)?.row;
            if top {
                cu.iter().position(|c| c.row >= row)
            } else {
                cu.iter().rposition(|c| c.row <= row)
            }
        };
        let a = ix(&l.start).or_else(|| near(&l.start, true)).unwrap_or(0);
        let b = ix(&l.end)
            .or_else(|| near(&l.end, false))
            .unwrap_or(cu.len() - 1);
        Some((a.min(b), a.max(b)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATRIX: &str = "STEP {\nCOL=2\nNAME=PANEL\n}\nSTEP {\nCOL=1\nNAME=PCB\n}\n\
LAYER {\nROW=3\nCONTEXT=BOARD\nTYPE=SIGNAL\nNAME=BOT\nPOLARITY=POSITIVE\n}\n\
LAYER {\nROW=1\nCONTEXT=BOARD\nTYPE=SIGNAL\nNAME=TOP\nPOLARITY=POSITIVE\n}\n\
LAYER {\nROW=2\nCONTEXT=BOARD\nTYPE=POWER_GROUND\nNAME=GND\nPOLARITY=NEGATIVE\n}\n\
LAYER {\nROW=4\nCONTEXT=BOARD\nTYPE=DRILL\nNAME=D12\nSTART_NAME=TOP\nEND_NAME=GND\n}\n\
LAYER {\nROW=5\nCONTEXT=BOARD\nTYPE=DRILL\nNAME=D13\nSTART_NAME=\nEND_NAME=\n}\n\
LAYER {\nROW=6\nCONTEXT=MISC\nTYPE=DOCUMENT\nNAME=NOTES\n}\n";

    #[test]
    fn matrix_order_and_spans() {
        let m = Matrix::parse("matrix/matrix", MATRIX).unwrap();
        assert_eq!(m.steps[0].name, "PCB");
        let names: Vec<_> = m.copper().iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["TOP", "GND", "BOT"]);
        assert!(m.layer("gnd").unwrap().negative);
        assert_eq!(m.span(m.layer("D12").unwrap()), Some((0, 1)));
        assert_eq!(m.span(m.layer("D13").unwrap()), Some((0, 2)));
        assert!(!m.layer("NOTES").unwrap().board);
        assert!(Matrix::parse("m", "LAYER {\nNAME=X\n}\n").is_err());
    }

    #[test]
    fn info_names_and_units() {
        let i = Info::parse(
            "misc/info",
            "JOB_NAME=demo\nODB_VERSION_MAJOR=8\nODB_VERSION_MINOR=1\nUNITS=MM\n",
        )
        .unwrap();
        assert_eq!(i.name.as_deref(), Some("demo"));
        assert_eq!(i.version(), "8.1");
        assert_eq!(i.default_units(), Units::Mm);
        assert_eq!(Info::default().default_units(), Units::Inch);
    }
}

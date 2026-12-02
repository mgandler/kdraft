//! Step header (`stephdr`), drill `tools`, `attrlist` files and the
//! standard font.

use std::collections::BTreeMap;

use kdraft_board::geom::Point;
use serde::Serialize;

use crate::error::R;
use crate::text::{field, num, strip_comment, units_directive, Structured, Units};

/// A nested step placement (STEP-REPEAT).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepRepeat {
    pub name: String,
    pub at: Point,
    pub dx: f64,
    pub dy: f64,
    pub nx: u32,
    pub ny: u32,
    pub angle: f64,
    pub flip: bool,
    pub mirror: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StepHeader {
    pub datum: Point,
    pub origin: Point,
    pub repeats: Vec<StepRepeat>,
}

impl StepHeader {
    pub fn parse(file: &str, text: &str, default_units: Units) -> R<StepHeader> {
        let u = units_directive(text).unwrap_or(default_units);
        let s = Structured::parse(file, text)?;
        let n = |k: &str| s.get(k).and_then(num).map(|v| u.mm(v)).unwrap_or(0.0);
        let mut h = StepHeader {
            datum: Point::new(n("X_DATUM"), n("Y_DATUM")),
            origin: Point::new(n("X_ORIGIN"), n("Y_ORIGIN")),
            repeats: Vec::new(),
        };
        for f in s.arrays("STEP-REPEAT") {
            let g = |k: &str| field(f, k).and_then(num).unwrap_or(0.0);
            let Some(name) = field(f, "NAME").filter(|n| !n.is_empty()) else {
                continue;
            };
            h.repeats.push(StepRepeat {
                name: name.to_string(),
                at: Point::new(u.mm(g("X")), u.mm(g("Y"))),
                dx: u.mm(g("DX")),
                dy: u.mm(g("DY")),
                nx: g("NX").max(0.0) as u32,
                ny: g("NY").max(0.0) as u32,
                angle: g("ANGLE"),
                flip: field(f, "FLIP").is_some_and(|v| v.eq_ignore_ascii_case("YES")),
                mirror: field(f, "MIRROR").is_some_and(|v| v.eq_ignore_ascii_case("YES")),
            });
        }
        Ok(h)
    }
}

/// Plating of a drill tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolType {
    Plated,
    NonPlated,
    Via,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tool {
    pub num: i64,
    pub kind: ToolType,
    pub kind2: Option<String>,
    /// Finished size, mm; `None` when unset (-1).
    pub finish: Option<f64>,
    pub drill: Option<f64>,
    pub min_tol: f64,
    pub max_tol: f64,
}

/// A drill layer's `tools` file: sizes in mils or microns by its units.
pub fn tools(file: &str, text: &str, default_units: Units) -> R<Vec<Tool>> {
    let u = units_directive(text).unwrap_or(default_units);
    let s = Structured::parse(file, text)?;
    let mut out = Vec::new();
    for f in s.arrays("TOOLS") {
        let size = |k: &str| {
            field(f, k)
                .and_then(num)
                .filter(|v| *v >= 0.0)
                .map(|v| u.size_mm(v))
        };
        let kind = match field(f, "TYPE").map(|t| t.to_ascii_uppercase()) {
            Some(t) if t == "NON_PLATED" => ToolType::NonPlated,
            Some(t) if t == "VIA" => ToolType::Via,
            _ => ToolType::Plated,
        };
        out.push(Tool {
            num: field(f, "NUM").and_then(|v| v.parse().ok()).unwrap_or(0),
            kind,
            kind2: field(f, "TYPE2")
                .filter(|v| !v.is_empty())
                .map(str::to_string),
            finish: size("FINISH_SIZE"),
            drill: size("DRILL_SIZE"),
            min_tol: size("MIN_TOL").unwrap_or(0.0),
            max_tol: size("MAX_TOL").unwrap_or(0.0),
        });
    }
    Ok(out)
}

/// An `attrlist` file: attribute name to value (system attributes keep
/// their leading dot) and its units.
pub fn attrlist(text: &str) -> (Option<Units>, BTreeMap<String, String>) {
    let mut m = BTreeMap::new();
    for raw in text.lines() {
        let l = strip_comment(raw).trim();
        if let Some((k, v)) = l.split_once('=') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("UNITS") {
                continue;
            }
            m.insert(k.to_string(), v.trim().to_string());
        }
    }
    (units_directive(text), m)
}

/// A stroke of a font glyph: start, end, width (glyph units), round end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stroke {
    pub a: Point,
    pub b: Point,
    pub width: f64,
    pub round: bool,
}

/// A stroke font (`fonts/standard`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Font {
    pub xsize: f64,
    pub ysize: f64,
    pub offset: f64,
    pub glyphs: BTreeMap<char, Vec<Stroke>>,
}

impl Font {
    pub fn parse(text: &str) -> Font {
        let mut f = Font {
            xsize: 1.0,
            ysize: 1.0,
            ..Default::default()
        };
        let mut cur: Option<(char, Vec<Stroke>)> = None;
        for raw in text.lines() {
            let l = strip_comment(raw).trim_end();
            let t = l.trim_start();
            if let Some(rest) = t.strip_prefix("XSIZE") {
                f.xsize = num(rest).unwrap_or(1.0);
            } else if let Some(rest) = t.strip_prefix("YSIZE") {
                f.ysize = num(rest).unwrap_or(1.0);
            } else if let Some(rest) = t.strip_prefix("OFFSET") {
                f.offset = num(rest).unwrap_or(0.0);
            } else if let Some(rest) = t.strip_prefix("CHAR") {
                // `CHAR<c>` or `CHAR <c>`.
                let c = rest.trim().chars().next().or_else(|| rest.chars().next());
                cur = c.map(|c| (c, Vec::new()));
            } else if t.starts_with("ECHAR") {
                if let Some((c, v)) = cur.take() {
                    f.glyphs.insert(c, v);
                }
            } else if let Some(rest) = t.strip_prefix("LINE") {
                let v: Vec<&str> = rest.split_whitespace().collect();
                let s = (|| {
                    Some(Stroke {
                        a: Point::new(num(v.first()?)?, num(v.get(1)?)?),
                        b: Point::new(num(v.get(2)?)?, num(v.get(3)?)?),
                        round: !v.get(5).is_some_and(|s| s.eq_ignore_ascii_case("S")),
                        width: num(v.get(6)?)?,
                    })
                })();
                if let (Some(s), Some((_, list))) = (s, cur.as_mut()) {
                    list.push(s);
                }
            }
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stephdr_tools_attrlist_font() {
        let h = StepHeader::parse(
            "stephdr",
            "UNITS=INCH\nX_DATUM=0\nY_DATUM=0\nSTEP-REPEAT {\nNAME=1UP\nX=1.5\nY=1.6\nDX=1.2\nDY=1.2\nNX=6\nNY=6\nANGLE=0\nFLIP=NO\nMIRROR=NO\n}\n",
            Units::Mm,
        )
        .unwrap();
        assert_eq!(h.repeats.len(), 1);
        assert!((h.repeats[0].at.x - 1.5 * 25.4).abs() < 1e-9);
        assert_eq!(h.repeats[0].nx, 6);
        let t = tools(
            "tools",
            "UNITS=INCH\nTHICKNESS=0\nTOOLS {\nNUM=1\nTYPE=NON_PLATED\nFINISH_SIZE=11.5\nDRILL_SIZE=13.5\n}\nTOOLS {\nNUM=2\nTYPE=VIA\nFINISH_SIZE=-1\n}\n",
            Units::Mm,
        )
        .unwrap();
        assert_eq!(t[0].kind, ToolType::NonPlated);
        assert!((t[0].finish.unwrap() - 11.5 * 0.0254).abs() < 1e-12);
        assert_eq!(t[1].finish, None);
        let t = tools(
            "tools",
            "UNITS=MM\nTOOLS {\nNUM=1\nTYPE=PLATED\nFINISH_SIZE=300\n}\n",
            Units::Inch,
        )
        .unwrap();
        assert!((t[0].finish.unwrap() - 0.3).abs() < 1e-12);
        let (u, a) = attrlist("UNITS=MM\n.copper_weight = 35\ncomment = x\n");
        assert_eq!(u, Some(Units::Mm));
        assert_eq!(a[".copper_weight"], "35");
        let f = Font::parse("XSIZE 0.302\nYSIZE 0.302\nOFFSET 0\nCHAR!\nLINE 0 0 0 0.2 P R 0.012\nLINE 0 -0.1 0 -0.1 P S 0.012\nECHAR\nCHAR ~\nLINE -0.1 0.15 -0.05 0.2 P R 0.012\nECHAR\n");
        assert_eq!(f.glyphs[&'!'].len(), 2);
        assert!(!f.glyphs[&'!'][1].round);
        assert_eq!(f.glyphs[&'~'].len(), 1);
    }
}

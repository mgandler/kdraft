//! Layer and symbol `features` files, and the step and layer `profile`
//! (a features file with one surface).

use kdraft_board::geom::Point;
use serde::Serialize;

use crate::error::{OdbError, R};
use crate::geom::{Contour, Seg};
use crate::text::{num, record, strip_comment, tokens, units_directive, unquote, Units};

/// A symbol referenced by features: its name and the units its size is in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SymbolRef {
    pub name: String,
    pub units: Units,
}

/// Pad and text orientation: clockwise degrees, then mirror in x.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
pub struct Orient {
    pub angle: f64,
    pub mirror: bool,
}

/// One feature.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Shape {
    Line {
        start: Point,
        end: Point,
        sym: usize,
    },
    Pad {
        at: Point,
        sym: usize,
        /// Resize factor of a user-defined symbol, mm.
        resize: Option<f64>,
        orient: Orient,
    },
    Arc {
        start: Point,
        end: Point,
        center: Point,
        sym: usize,
        cw: bool,
    },
    Text {
        at: Point,
        font: String,
        orient: Orient,
        /// Character width with spacing and capital height, mm.
        xsize: f64,
        ysize: f64,
        /// Stroke width, mm.
        width: f64,
        text: String,
        version: u8,
    },
    Barcode {
        at: Point,
        orient: Orient,
        /// Element width and bar height, mm.
        w: f64,
        h: f64,
        text: String,
    },
    Surface {
        contours: Vec<Contour>,
    },
}

/// A feature with its polarity, attributes and source line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Feature {
    pub shape: Shape,
    pub negative: bool,
    /// (attribute index, value) as written.
    pub attrs: Vec<(usize, Option<String>)>,
    pub id: Option<u64>,
    /// Index of the feature in the file (FID numbers count from 0).
    pub index: usize,
    pub line: usize,
}

/// A parsed features file.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Features {
    pub units: Option<Units>,
    pub symbols: Vec<SymbolRef>,
    pub attr_names: Vec<String>,
    pub attr_texts: Vec<String>,
    pub features: Vec<Feature>,
    /// Records kdraft could not read (file:line: message); never fatal.
    pub warnings: Vec<String>,
}

impl Features {
    /// Name of attribute `i`.
    pub fn attr_name(&self, i: usize) -> Option<&str> {
        self.attr_names.get(i).map(String::as_str)
    }

    /// Value of attribute `name` on a feature (text attributes resolved).
    pub fn attr<'a>(&'a self, f: &'a Feature, name: &str) -> Option<Option<&'a str>> {
        f.attrs.iter().find_map(|(i, v)| {
            (self.attr_name(*i)? == name).then(|| {
                v.as_deref().map(|v| {
                    v.parse::<usize>()
                        .ok()
                        .and_then(|k| self.attr_texts.get(k).map(String::as_str))
                        .unwrap_or(v)
                })
            })
        })
    }
}

fn orient(f: &[&str], i: usize) -> Option<(Orient, usize)> {
    let o: f64 = num(f.get(i)?)?;
    let code = o as i64;
    match code {
        0..=7 if (o - code as f64).abs() < 1e-9 => Some((
            Orient {
                angle: 90.0 * (code % 4) as f64,
                mirror: code >= 4,
            },
            1,
        )),
        8 | 9 => Some((
            Orient {
                angle: num(f.get(i + 1)?)?,
                mirror: code == 9,
            },
            2,
        )),
        _ => None,
    }
}

fn attrs(s: Option<&str>) -> Vec<(usize, Option<String>)> {
    let Some(s) = s else { return Vec::new() };
    s.split(',')
        .filter_map(|a| {
            let a = a.trim();
            if a.is_empty() {
                return None;
            }
            match a.split_once('=') {
                Some((k, v)) => Some((k.trim().parse().ok()?, Some(v.trim().to_string()))),
                None => Some((a.parse().ok()?, None)),
            }
        })
        .collect()
}

/// A surface being read: contours, negative, attributes, id, line.
type OpenSurface = (
    Vec<Contour>,
    bool,
    Vec<(usize, Option<String>)>,
    Option<u64>,
    usize,
);

/// Parses a features file. `default_units` applies when the file has no
/// UNITS directive. Unreadable records become warnings; a broken surface
/// (no SE) is an error with its line.
pub fn parse(file: &str, text: &str, default_units: Units) -> R<Features> {
    let units = units_directive(text);
    let u = units.unwrap_or(default_units);
    let mut out = Features {
        units,
        ..Default::default()
    };
    let mm = |v: f64| u.mm(v);
    let pt = |f: &[&str], i: usize| -> Option<Point> {
        Some(Point::new(mm(num(f.get(i)?)?), mm(num(f.get(i + 1)?)?)))
    };
    let mut surface: Option<OpenSurface> = None;
    let mut contour: Option<Contour> = None;
    let mut index = 0usize;
    for (ln, raw) in text.lines().enumerate() {
        let line_no = ln + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("UNITS") || line.starts_with("ID=") || line.starts_with("ID ") {
            continue;
        }
        let head = line.split_whitespace().next().unwrap_or("");
        // Inside a surface: polygon records until SE.
        if let Some((contours, _, _, _, _)) = surface.as_mut() {
            let f = tokens(line);
            let bad = |m: &str| OdbError::syntax(file, line_no, m.to_string());
            match head {
                "OB" => {
                    if contour.is_some() {
                        return Err(bad("OB before the previous polygon's OE"));
                    }
                    let start = pt(&f, 1).ok_or_else(|| bad("OB needs x y"))?;
                    let island = !f.get(3).is_some_and(|t| t.eq_ignore_ascii_case("H"));
                    contour = Some(Contour {
                        island,
                        start,
                        segs: Vec::new(),
                    });
                }
                "OS" => {
                    let p = pt(&f, 1).ok_or_else(|| bad("OS needs x y"))?;
                    contour
                        .as_mut()
                        .ok_or_else(|| bad("OS outside a polygon"))?
                        .segs
                        .push(Seg::Line(p));
                }
                "OC" => {
                    let to = pt(&f, 1).ok_or_else(|| bad("OC needs xe ye xc yc cw"))?;
                    let center = pt(&f, 3).ok_or_else(|| bad("OC needs xe ye xc yc cw"))?;
                    let cw = f.get(5).is_some_and(|t| t.eq_ignore_ascii_case("Y"));
                    contour
                        .as_mut()
                        .ok_or_else(|| bad("OC outside a polygon"))?
                        .segs
                        .push(Seg::Arc { to, center, cw });
                }
                "OE" => {
                    let c = contour.take().ok_or_else(|| bad("OE without OB"))?;
                    if !c.segs.is_empty() {
                        contours.push(c);
                    }
                }
                "SE" => {
                    if contour.is_some() {
                        return Err(bad("SE inside an open polygon"));
                    }
                    if let Some((contours, negative, a, id, l)) = surface.take() {
                        out.features.push(Feature {
                            shape: Shape::Surface { contours },
                            negative,
                            attrs: a,
                            id,
                            index,
                            line: l,
                        });
                        index += 1;
                    }
                }
                _ => return Err(bad(&format!("unexpected {head:?} inside a surface"))),
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('$') {
            // `$n name [I|M]`
            let f = tokens(rest);
            let (Some(n), Some(name)) = (f.first().and_then(|n| n.parse::<usize>().ok()), f.get(1))
            else {
                out.warnings
                    .push(format!("{file}:{line_no}: bad symbol line"));
                continue;
            };
            let su = match f.get(2).map(|s| s.to_ascii_uppercase()) {
                Some(s) if s == "I" => Units::Inch,
                Some(s) if s == "M" => Units::Mm,
                _ => u,
            };
            if out.symbols.len() <= n {
                out.symbols.resize(
                    n + 1,
                    SymbolRef {
                        name: String::new(),
                        units: u,
                    },
                );
            }
            out.symbols[n] = SymbolRef {
                name: name.to_string(),
                units: su,
            };
            continue;
        }
        if let Some(rest) = line.strip_prefix('@') {
            if let Some((n, name)) = rest.split_once(char::is_whitespace) {
                if let Ok(n) = n.parse::<usize>() {
                    if out.attr_names.len() <= n {
                        out.attr_names.resize(n + 1, String::new());
                    }
                    out.attr_names[n] = name.trim().to_string();
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('&') {
            if let Some((n, t)) = rest.split_once(char::is_whitespace) {
                if let Ok(n) = n.parse::<usize>() {
                    if out.attr_texts.len() <= n {
                        out.attr_texts.resize(n + 1, String::new());
                    }
                    out.attr_texts[n] = t.trim().to_string();
                }
            }
            continue;
        }
        let r = record(line);
        let f = &r.fields;
        let pol = |i: usize| f.get(i).is_some_and(|t| t.eq_ignore_ascii_case("N"));
        let sym = |i: usize| f.get(i).and_then(|t| t.parse::<usize>().ok());
        let shape = match head {
            "UNITS" | "ID" | "F" => continue,
            "L" => (|| {
                Some((
                    Shape::Line {
                        start: pt(f, 1)?,
                        end: pt(f, 3)?,
                        sym: sym(5)?,
                    },
                    pol(6),
                ))
            })(),
            "P" => (|| {
                let at = pt(f, 1)?;
                // `<sym>` or `-1 <sym> <resize>`
                let (s, resize, next) = if f.get(3) == Some(&"-1") {
                    (sym(4)?, Some(u.size_mm(num(f.get(5)?)?)), 6)
                } else {
                    (sym(3)?, None, 4)
                };
                let negative = pol(next);
                let (o, _) = orient(f, next + 2)?;
                Some((
                    Shape::Pad {
                        at,
                        sym: s,
                        resize,
                        orient: o,
                    },
                    negative,
                ))
            })(),
            "A" => (|| {
                Some((
                    Shape::Arc {
                        start: pt(f, 1)?,
                        end: pt(f, 3)?,
                        center: pt(f, 5)?,
                        sym: sym(7)?,
                        cw: f.get(10).is_some_and(|t| t.eq_ignore_ascii_case("Y")),
                    },
                    pol(8),
                ))
            })(),
            "T" => (|| {
                let at = pt(f, 1)?;
                let font = f.get(3)?.to_string();
                let negative = pol(4);
                let (o, k) = orient(f, 5)?;
                let i = 5 + k;
                Some((
                    Shape::Text {
                        at,
                        font,
                        orient: o,
                        xsize: mm(num(f.get(i)?)?),
                        ysize: mm(num(f.get(i + 1)?)?),
                        width: num(f.get(i + 2)?)? * 12.0 * 0.0254,
                        text: unquote(f.get(i + 3)?).to_string(),
                        version: f.get(i + 4).and_then(|v| v.parse().ok()).unwrap_or(0),
                    },
                    negative,
                ))
            })(),
            "B" => (|| {
                let at = pt(f, 1)?;
                let negative = pol(5);
                let (o, k) = orient(f, 6)?;
                let i = 6 + k; // `E`
                Some((
                    Shape::Barcode {
                        at,
                        orient: o,
                        w: mm(num(f.get(i + 1)?)?),
                        h: mm(num(f.get(i + 2)?)?),
                        text: f.last().map(|t| unquote(t).to_string()).unwrap_or_default(),
                    },
                    negative,
                ))
            })(),
            "S" => {
                surface = Some((Vec::new(), pol(1), attrs(r.attrs), r.id, line_no));
                continue;
            }
            _ => {
                out.warnings
                    .push(format!("{file}:{line_no}: unknown record {head:?} skipped"));
                continue;
            }
        };
        match shape {
            Some((shape, negative)) => {
                out.features.push(Feature {
                    shape,
                    negative,
                    attrs: attrs(r.attrs),
                    id: r.id,
                    index,
                    line: line_no,
                });
                index += 1;
            }
            None => {
                out.warnings
                    .push(format!("{file}:{line_no}: cannot read {head} record"));
                index += 1;
            }
        }
    }
    if surface.is_some() {
        return Err(OdbError::file(file, "a surface is not closed with SE"));
    }
    // Symbols must exist for every reference.
    for f in &out.features {
        let s = match &f.shape {
            Shape::Line { sym, .. } | Shape::Pad { sym, .. } | Shape::Arc { sym, .. } => Some(*sym),
            _ => None,
        };
        if let Some(s) = s {
            if out.symbols.get(s).is_none_or(|x| x.name.is_empty()) {
                out.warnings
                    .push(format!("{file}:{}: symbol {s} is not defined", f.line));
            }
        }
    }
    Ok(out)
}

/// The outline of a profile file: its surface's contours (empty if none).
pub fn profile(file: &str, text: &str, default_units: Units) -> R<Vec<Contour>> {
    let f = parse(file, text, default_units)?;
    Ok(f.features
        .into_iter()
        .filter(|x| !x.negative)
        .flat_map(|x| match x.shape {
            Shape::Surface { contours } => contours,
            _ => Vec::new(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEAT: &str = "UNITS=INCH\nID=1\n#\n$0 r10\n$1 rect20x60 M\n$2 s5 I\n@0 .drill\n@1 .pad_usage\n&0 via\n\
F 6\n\
L 0 0 1 0 0 P 0;0=0\n\
P 1.0 2.0 1 P 0 8 30.0;;ID=7205\n\
P 1 1 -1 2 500 N 0 5\n\
A 0 0 0 0 1 0 0 P 0 Y\n\
S P 0;1=3\nOB 0 0 I\nOS 1 0\nOC 1 1 1 0.5 N\nOS 0 1\nOE\nOB 0.2 0.2 H\nOS 0.2 0.4\nOS 0.4 0.4\nOE\nSE\n\
T 1 2 standard P 8 45 0.1 0.12 2.0 'HELLO WORLD' 1\n";

    #[test]
    fn features_records() {
        let f = parse("l/features", FEAT, Units::Mm).unwrap();
        assert_eq!(f.units, Some(Units::Inch));
        assert_eq!(f.symbols[1].units, Units::Mm);
        assert_eq!(f.symbols[2].units, Units::Inch);
        assert_eq!(f.features.len(), 6, "{:?}", f.warnings);
        match &f.features[0].shape {
            Shape::Line { end, .. } => assert!((end.x - 25.4).abs() < 1e-12),
            o => panic!("{o:?}"),
        }
        assert_eq!(f.attr(&f.features[0], ".drill"), Some(Some("via")));
        match &f.features[1].shape {
            Shape::Pad { orient, .. } => assert_eq!(orient.angle, 30.0),
            o => panic!("{o:?}"),
        }
        assert_eq!(f.features[1].id, Some(7205));
        match &f.features[2].shape {
            Shape::Pad { resize, orient, .. } => {
                assert!((resize.unwrap() - 0.0254 * 500.0).abs() < 1e-9);
                assert!(orient.mirror && orient.angle == 90.0);
            }
            o => panic!("{o:?}"),
        }
        assert!(f.features[2].negative);
        match &f.features[3].shape {
            Shape::Arc { cw, start, end, .. } => assert!(*cw && start == end),
            o => panic!("{o:?}"),
        }
        match &f.features[4].shape {
            Shape::Surface { contours } => {
                assert_eq!(contours.len(), 2);
                assert!(contours[0].island && !contours[1].island);
            }
            o => panic!("{o:?}"),
        }
        match &f.features[5].shape {
            Shape::Text {
                text,
                width,
                orient,
                version,
                ..
            } => {
                assert_eq!(text, "HELLO WORLD");
                assert!((width - 2.0 * 12.0 * 0.0254).abs() < 1e-12);
                assert_eq!(orient.angle, 45.0);
                assert_eq!(*version, 1);
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(f.features[5].index, 5);
    }

    #[test]
    fn default_units_and_errors() {
        let f = parse("x", "$0 r10\nP 1 1 0 P 0 0\n", Units::Mm).unwrap();
        match &f.features[0].shape {
            Shape::Pad { at, .. } => assert_eq!(at.x, 1.0),
            o => panic!("{o:?}"),
        }
        let e = parse("x", "UNITS=MM\nS P 0\nOB 0 0 I\nOS 1 1\nSE\n", Units::Mm).unwrap_err();
        assert!(e.to_string().starts_with("x:5:"), "{e}");
        assert!(parse("x", "S P 0\nOB 0 0 I\nOS 1 1\nOE\n", Units::Mm).is_err());
        let f = parse("x", "P 1 nonsense\nQ 1 2\n", Units::Mm).unwrap();
        assert_eq!(f.warnings.len(), 2);
    }

    #[test]
    fn profile_contours() {
        let p = profile(
            "profile",
            "UNITS=MM\nS P 0\nOB 0 0 I\nOS 10 0\nOS 10 5\nOS 0 5\nOS 0 0\nOE\nSE\n",
            Units::Inch,
        )
        .unwrap();
        assert_eq!(p.len(), 1);
        assert!((crate::geom::area(&p) - 50.0).abs() < 1e-9);
    }
}

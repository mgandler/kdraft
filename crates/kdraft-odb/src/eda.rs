//! `eda/data` (packages, pins, nets with their feature references) and
//! the component layers `comp_+_top` / `comp_+_bot`.

use std::collections::BTreeMap;

use kdraft_board::geom::Point;
use serde::Serialize;

use crate::error::R;
use crate::geom::{Contour, Seg};
use crate::text::{num, record, strip_comment, tokens, units_directive, unquote, Units};

/// A package outline record set.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Outline {
    Rect { min: Point, w: f64, h: f64 },
    Circle { c: Point, r: f64 },
    Square { c: Point, half: f64 },
    Contours(Vec<Contour>),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pin {
    pub name: String,
    /// `T` through hole, `B` blind, `S` surface.
    pub kind: char,
    pub center: Point,
    /// E, M, N or U.
    pub etype: char,
    /// S, D, T, R, P, N, H or U.
    pub mtype: char,
    pub outlines: Vec<Outline>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Package {
    pub name: String,
    pub pitch: f64,
    /// Bounding box (package frame).
    pub min: Point,
    pub max: Point,
    pub outlines: Vec<Outline>,
    pub pins: Vec<Pin>,
}

/// A feature of a net: layer index (LYR list), feature number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FeatureRef {
    pub layer: usize,
    pub feature: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Net {
    pub name: String,
    /// Features of the net (copper, holes) from its subnets.
    pub features: Vec<FeatureRef>,
    /// Toeprint subnets with the features each one owns.
    pub toeprints: Vec<ToeprintRef>,
}

/// A toeprint subnet (`SNT TOP`): side, component number, toeprint number
/// and its features.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeprintRef {
    pub bottom: bool,
    pub comp: usize,
    pub toeprint: usize,
    pub features: Vec<FeatureRef>,
}

/// `eda/data`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct EdaData {
    pub source: Option<String>,
    /// Layer names that FID records index.
    pub layers: Vec<String>,
    pub nets: Vec<Net>,
    pub packages: Vec<Package>,
    pub warnings: Vec<String>,
}

fn pt(u: Units, f: &[&str], i: usize) -> Option<Point> {
    Some(Point::new(u.mm(num(f.get(i)?)?), u.mm(num(f.get(i + 1)?)?)))
}

/// Parses outline records into `out`; returns true when the line was one.
fn outline_line(
    u: Units,
    head: &str,
    f: &[&str],
    out: &mut Vec<Outline>,
    open: &mut Option<Vec<Contour>>,
    poly: &mut Option<Contour>,
) -> Option<bool> {
    match head {
        "RC" => {
            out.push(Outline::Rect {
                min: pt(u, f, 1)?,
                w: u.mm(num(f.get(3)?)?),
                h: u.mm(num(f.get(4)?)?),
            });
        }
        "CR" => out.push(Outline::Circle {
            c: pt(u, f, 1)?,
            r: u.mm(num(f.get(3)?)?),
        }),
        "SQ" => out.push(Outline::Square {
            c: pt(u, f, 1)?,
            half: u.mm(num(f.get(3)?)?),
        }),
        "CT" => *open = Some(Vec::new()),
        "OB" => {
            let island = !f.get(3).is_some_and(|t| t.eq_ignore_ascii_case("H"));
            *poly = Some(Contour {
                island,
                start: pt(u, f, 1)?,
                segs: Vec::new(),
            });
        }
        "OS" => poly.as_mut()?.segs.push(Seg::Line(pt(u, f, 1)?)),
        "OC" => {
            let cw = f.get(5).is_some_and(|t| t.eq_ignore_ascii_case("Y"));
            poly.as_mut()?.segs.push(Seg::Arc {
                to: pt(u, f, 1)?,
                center: pt(u, f, 3)?,
                cw,
            });
        }
        "OE" => {
            let c = poly.take()?;
            match open.as_mut() {
                Some(v) => v.push(c),
                None => out.push(Outline::Contours(vec![c])),
            }
        }
        "CE" => {
            let v = open.take()?;
            out.push(Outline::Contours(v));
        }
        _ => return Some(false),
    }
    Some(true)
}

impl EdaData {
    pub fn parse(file: &str, text: &str, default_units: Units) -> R<EdaData> {
        let u = units_directive(text).unwrap_or(default_units);
        let mut d = EdaData::default();
        let mut open: Option<Vec<Contour>> = None;
        let mut poly: Option<Contour> = None;
        // Where outline records go: package or its last pin.
        let mut in_pin = false;
        // FIDs after `SNT TOP` belong to that toeprint.
        let mut in_toeprint = false;
        for (ln, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            let r = record(line);
            let f = &r.fields;
            let head = f.first().copied().unwrap_or("");
            let warn =
                |d: &mut EdaData, m: &str| d.warnings.push(format!("{file}:{}: {m}", ln + 1));
            match head {
                "HDR" => d.source = Some(f[1..].join(" ")),
                "LYR" => d.layers = f[1..].iter().map(|s| s.to_string()).collect(),
                "NET" => {
                    let name = line[3..].split(';').next().unwrap_or("").trim().to_string();
                    d.nets.push(Net {
                        name,
                        features: Vec::new(),
                        toeprints: Vec::new(),
                    });
                    in_toeprint = false;
                }
                "FID" => {
                    let (Some(l), Some(n)) = (
                        f.get(2).and_then(|v| v.parse().ok()),
                        f.get(3).and_then(|v| v.parse().ok()),
                    ) else {
                        warn(&mut d, "bad FID");
                        continue;
                    };
                    if f.get(1).is_some_and(|t| {
                        t.eq_ignore_ascii_case("C")
                            || t.eq_ignore_ascii_case("H")
                            || t.eq_ignore_ascii_case("L")
                    }) {
                        if let Some(net) = d.nets.last_mut() {
                            let r = FeatureRef {
                                layer: l,
                                feature: n,
                            };
                            net.features.push(r);
                            if in_toeprint {
                                if let Some(t) = net.toeprints.last_mut() {
                                    t.features.push(r);
                                }
                            }
                        }
                    }
                }
                "PKG" => {
                    in_pin = false;
                    let rec = (|| {
                        Some(Package {
                            name: f.get(1)?.to_string(),
                            pitch: u.mm(num(f.get(2)?)?),
                            min: pt(u, f, 3)?,
                            max: pt(u, f, 5)?,
                            outlines: Vec::new(),
                            pins: Vec::new(),
                        })
                    })();
                    match rec {
                        Some(p) => d.packages.push(p),
                        None => {
                            warn(&mut d, "bad PKG record");
                            d.packages.push(Package {
                                name: f.get(1).unwrap_or(&"?").to_string(),
                                pitch: 0.0,
                                min: Point::ORIGIN,
                                max: Point::ORIGIN,
                                outlines: Vec::new(),
                                pins: Vec::new(),
                            });
                        }
                    }
                }
                "PIN" => {
                    let Some(pkg) = d.packages.last_mut() else {
                        warn(&mut d, "PIN before PKG");
                        continue;
                    };
                    let pin = (|| {
                        Some(Pin {
                            name: f.get(1)?.to_string(),
                            kind: f.get(2)?.chars().next()?,
                            center: pt(u, f, 3)?,
                            etype: f.get(6).and_then(|t| t.chars().next()).unwrap_or('U'),
                            mtype: f.get(7).and_then(|t| t.chars().next()).unwrap_or('U'),
                            outlines: Vec::new(),
                        })
                    })();
                    match pin {
                        Some(p) => {
                            pkg.pins.push(p);
                            in_pin = true;
                        }
                        None => warn(&mut d, "bad PIN record"),
                    }
                }
                "SNT" => {
                    // `SNT TOP <T|B> <comp> <toeprint>`; other subnets
                    // (TRC, VIA, PLN) only group FIDs.
                    in_toeprint = false;
                    if f.get(1).is_some_and(|t| t.eq_ignore_ascii_case("TOP")) {
                        let t = (|| {
                            Some(ToeprintRef {
                                bottom: f.get(2)?.eq_ignore_ascii_case("B"),
                                comp: f.get(3)?.parse().ok()?,
                                toeprint: f.get(4)?.parse().ok()?,
                                features: Vec::new(),
                            })
                        })();
                        match (t, d.nets.last_mut()) {
                            (Some(t), Some(net)) => {
                                net.toeprints.push(t);
                                in_toeprint = true;
                            }
                            _ => warn(&mut d, "bad SNT TOP record"),
                        }
                    }
                }
                "PRP" | "FGR" | "TOP" => {}
                h => {
                    let Some(pkg) = d.packages.last_mut() else {
                        continue;
                    };
                    let target = if in_pin {
                        match pkg.pins.last_mut() {
                            Some(p) => &mut p.outlines,
                            None => &mut pkg.outlines,
                        }
                    } else {
                        &mut pkg.outlines
                    };
                    if outline_line(u, h, f, target, &mut open, &mut poly).is_none() {
                        warn(&mut d, &format!("bad {h} record"));
                    }
                }
            }
        }
        Ok(d)
    }

    /// Net of each feature of layer `layer` (by feature number).
    pub fn feature_nets(&self, layer: &str) -> BTreeMap<usize, usize> {
        let Some(li) = self
            .layers
            .iter()
            .position(|l| l.eq_ignore_ascii_case(layer))
        else {
            return BTreeMap::new();
        };
        let mut m = BTreeMap::new();
        for (ni, n) in self.nets.iter().enumerate() {
            for f in n.features.iter().filter(|f| f.layer == li) {
                m.insert(f.feature, ni);
            }
        }
        m
    }
}

/// A toeprint: a pin of a placed component.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Toeprint {
    pub pin: usize,
    pub at: Point,
    pub rot: f64,
    pub mirror: bool,
    pub net: Option<usize>,
    pub name: String,
}

/// A component record with its properties, toeprints and BOM data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Component {
    pub pkg: usize,
    pub at: Point,
    /// Clockwise degrees.
    pub rot: f64,
    pub mirror: bool,
    pub name: String,
    pub part: String,
    pub attrs: Vec<(String, Option<String>)>,
    pub props: BTreeMap<String, String>,
    pub toeprints: Vec<Toeprint>,
    /// BOM DATA records (CPN, PKG, IPN, DSC, VPL_VND, VPL_MPN, VND, MPN).
    pub bom: Vec<(String, String)>,
    pub line: usize,
}

impl Component {
    /// DNP: the `.no_pop` attribute.
    pub fn not_populated(&self) -> bool {
        self.attrs.iter().any(|(n, v)| {
            n.eq_ignore_ascii_case(".no_pop")
                && v.as_deref().is_none_or(|v| !v.eq_ignore_ascii_case("no"))
        })
    }
}

/// Parses a components file.
pub fn components(
    file: &str,
    text: &str,
    default_units: Units,
) -> R<(Vec<Component>, Vec<String>)> {
    let u = units_directive(text).unwrap_or(default_units);
    let mut names: Vec<String> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut out: Vec<Component> = Vec::new();
    let mut warnings = Vec::new();
    let mut in_bom = false;
    for (ln, raw) in text.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with("# BOM DATA") || trimmed.eq_ignore_ascii_case("#BOM DATA") {
            in_bom = true;
            continue;
        }
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('@') {
            if let Some((n, name)) = rest.split_once(char::is_whitespace) {
                if let Ok(n) = n.parse::<usize>() {
                    if names.len() <= n {
                        names.resize(n + 1, String::new());
                    }
                    names[n] = name.trim().to_string();
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('&') {
            if let Some((n, t)) = rest.split_once(char::is_whitespace) {
                if let Ok(n) = n.parse::<usize>() {
                    if texts.len() <= n {
                        texts.resize(n + 1, String::new());
                    }
                    texts[n] = t.trim().to_string();
                }
            }
            continue;
        }
        let r = record(line);
        let f = &r.fields;
        let head = f.first().copied().unwrap_or("");
        match head {
            h if h.starts_with("UNITS") || h.starts_with("ID=") || h == "ID" => {}
            "CMP" => {
                in_bom = false;
                let c = (|| {
                    Some(Component {
                        pkg: f.get(1)?.parse().ok()?,
                        at: Point::new(u.mm(num(f.get(2)?)?), u.mm(num(f.get(3)?)?)),
                        rot: num(f.get(4)?)?,
                        mirror: f.get(5)?.eq_ignore_ascii_case("M"),
                        name: f.get(6)?.to_string(),
                        part: f.get(7).map(|s| s.to_string()).unwrap_or_default(),
                        attrs: r
                            .attrs
                            .map(|a| {
                                a.split(',')
                                    .filter_map(|x| {
                                        let (k, v) = match x.split_once('=') {
                                            Some((k, v)) => (k.trim(), Some(v.trim())),
                                            None => (x.trim(), None),
                                        };
                                        let name = names.get(k.parse::<usize>().ok()?)?.clone();
                                        let v = v.map(|v| {
                                            if name_is_text(&name) {
                                                v.parse::<usize>()
                                                    .ok()
                                                    .and_then(|i| texts.get(i).cloned())
                                                    .unwrap_or_else(|| v.to_string())
                                            } else {
                                                v.to_string()
                                            }
                                        });
                                        Some((name, v))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        props: BTreeMap::new(),
                        toeprints: Vec::new(),
                        bom: Vec::new(),
                        line: ln + 1,
                    })
                })();
                match c {
                    Some(c) => out.push(c),
                    None => warnings.push(format!("{file}:{}: bad CMP record", ln + 1)),
                }
            }
            "PRP" => {
                if let Some(c) = out.last_mut() {
                    let t = tokens(line);
                    if let (Some(n), Some(v)) = (t.get(1), t.get(2)) {
                        c.props.insert(n.to_string(), unquote(v).to_string());
                    }
                }
            }
            "TOP" => {
                if let Some(c) = out.last_mut() {
                    let tp = (|| {
                        Some(Toeprint {
                            pin: f.get(1)?.parse().ok()?,
                            at: Point::new(u.mm(num(f.get(2)?)?), u.mm(num(f.get(3)?)?)),
                            rot: num(f.get(4)?)?,
                            mirror: f.get(5)?.eq_ignore_ascii_case("M"),
                            net: f.get(6).and_then(|v| v.parse().ok()),
                            name: f
                                .get(8)
                                .map(|s| s.trim_end_matches(',').to_string())
                                .unwrap_or_default(),
                        })
                    })();
                    match tp {
                        Some(t) => c.toeprints.push(t),
                        None => warnings.push(format!("{file}:{}: bad TOP record", ln + 1)),
                    }
                }
            }
            k if in_bom
                || matches!(
                    k,
                    "CPN" | "PKG" | "IPN" | "DSC" | "VPL_VND" | "VPL_MPN" | "VND" | "MPN"
                ) =>
            {
                if let Some(c) = out.last_mut() {
                    let rest = line[k.len()..].trim();
                    let value = if k == "MPN" {
                        // `MPN <qualify> <chosen> <part>`
                        rest.splitn(3, char::is_whitespace)
                            .nth(2)
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    } else {
                        rest.to_string()
                    };
                    c.bom.push((k.to_string(), value));
                }
            }
            _ => warnings.push(format!("{file}:{}: unknown record {head:?}", ln + 1)),
        }
    }
    Ok((out, warnings))
}

/// Component attributes whose value indexes the text table (TEXT type).
fn name_is_text(name: &str) -> bool {
    !matches!(
        name,
        ".comp_mount_type"
            | ".comp_height"
            | ".comp_htol_plus"
            | ".comp_htol_minus"
            | ".no_pop"
            | ".comp_ignore"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDA: &str = "HDR KiCad EDA\nUNITS=MM\nLYR TOP BOT\n\
NET GND;;ID=1\nSNT TOP T 0 0\nFID C 0 5\nFID C 1 7\nNET +3V3\nSNT TRC\nFID C 0 6\n\
PKG R0603 1.6 -0.8 -0.4 0.8 0.4;;ID=3\nRC -0.8 -0.4 1.6 0.8\nPIN 1 S -0.75 0 0 E S ID=4\nRC -1 -0.4 0.5 0.8\n\
PIN 2 S 0.75 0 0 E S\nCT\nOB 0.5 -0.4 I\nOS 1 -0.4\nOS 1 0.4\nOS 0.5 0.4\nOS 0.5 -0.4\nOE\nCE\n";

    #[test]
    fn eda_packages_pins_nets() {
        let d = EdaData::parse("eda/data", EDA, Units::Inch).unwrap();
        assert_eq!(d.layers, vec!["TOP", "BOT"]);
        assert_eq!(d.nets.len(), 2);
        assert_eq!(d.nets[0].name, "GND");
        assert_eq!(d.feature_nets("top").get(&5), Some(&0));
        assert_eq!(d.feature_nets("TOP").get(&6), Some(&1));
        assert_eq!(d.feature_nets("BOT").get(&7), Some(&0));
        let p = &d.packages[0];
        assert_eq!(p.pins.len(), 2);
        assert_eq!(p.outlines.len(), 1);
        assert_eq!(p.pins[0].outlines.len(), 1);
        assert!(matches!(p.pins[1].outlines[0], Outline::Contours(_)));
        assert!((p.pins[1].center.x - 0.75).abs() < 1e-12);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    }

    const CMP: &str = "UNITS=INCH\n@0 .no_pop\n@1 .desc1\n@2 .comp_mount_type\n&0 Connector\n\
# CMP 0\nCMP 0 1.55 8.9 270.0 N J10 2300046 ;0,1=0,2=1\nPRP VALUE 'FAN 1654'\n\
TOP 0 6.568 5.2296 0.0 N 8 163 1\nTOP 1 6.568 5.204 0.0 N 8 164 2\n#\n# BOM DATA\nCPN M62X\nDSC 16-ETSSOP FAN1654\nMPN 0 Y MC74HC259ADT\n\
CMP 3 5.017 1.791 180.0 M C400 ??? ;2=1\n";

    #[test]
    fn components_records() {
        let (c, w) = components("comp_+_top/components", CMP, Units::Mm).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].name, "J10");
        assert!((c[0].at.x - 1.55 * 25.4).abs() < 1e-9);
        assert_eq!(c[0].rot, 270.0);
        assert!(c[0].not_populated());
        assert_eq!(c[0].props["VALUE"], "FAN 1654");
        assert_eq!(c[0].toeprints.len(), 2);
        assert_eq!(c[0].toeprints[1].name, "2");
        assert_eq!(
            c[0].attrs
                .iter()
                .find(|a| a.0 == ".desc1")
                .unwrap()
                .1
                .as_deref(),
            Some("Connector")
        );
        assert!(c[0].bom.contains(&("MPN".into(), "MC74HC259ADT".into())));
        assert!(c[1].mirror && !c[1].not_populated());
    }
}

//! `steps/<step>/boms/<bom>/bom`: the bill of materials of a step ("bom
//! (Bill Of Materials)", pp. 99-103). Sections HEADER, DESC_ALIASES,
//! RD_CPN (reference designator to customer part number), CPN_MPN
//! (manufacturer parts per customer part) and CP (descriptions per
//! customer part); `LNFILE` lines point into the source files and are
//! skipped, `FILE_END` ends the file. Units do not apply.

use std::collections::BTreeMap;

/// One manufacturer part of a customer part.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MfrPart {
    pub mpn: String,
    pub vendor: String,
    /// `CHS 1`: the chosen alternate.
    pub chosen: bool,
}

/// One customer part (CP section) with its manufacturer parts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomerPart {
    pub cpn: String,
    pub ipn: String,
    pub descriptions: Vec<String>,
    pub package: String,
    pub mfr: Vec<MfrPart>,
}

impl CustomerPart {
    /// The chosen manufacturer part, else the first.
    pub fn mfr_part(&self) -> Option<&MfrPart> {
        self.mfr
            .iter()
            .find(|m| m.chosen)
            .or_else(|| self.mfr.first())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bom {
    /// Reference designator to customer part number.
    pub refs: BTreeMap<String, String>,
    pub parts: BTreeMap<String, CustomerPart>,
    pub warnings: Vec<String>,
}

impl Bom {
    /// The customer part of reference `r`.
    pub fn part_of(&self, r: &str) -> Option<&CustomerPart> {
        self.parts.get(self.refs.get(r)?)
    }

    pub fn parse(file: &str, text: &str) -> Bom {
        let mut b = Bom::default();
        let mut section = "";
        let mut cur_ref: Option<String> = None;
        let mut cur_cpn: Option<String> = None;
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, val) = match line.split_once(char::is_whitespace) {
                Some((k, v)) => (k, v.trim()),
                None => (line, ""),
            };
            match key {
                "LNFILE" => continue,
                "FILE_END" => break,
                "HEADER" | "DESC_ALIASES" | "RD_CPN" | "CPN_MPN" | "CP" if val.is_empty() => {
                    section = match key {
                        "HEADER" => "header",
                        "DESC_ALIASES" => "aliases",
                        "RD_CPN" => "rd",
                        "CPN_MPN" => "mpn",
                        _ => "cp",
                    };
                    cur_ref = None;
                    cur_cpn = None;
                    continue;
                }
                // The specification spells one end marker CPN_MN_END in
                // its table and CPN_MPN_END in its example.
                k if k.ends_with("_END") => {
                    section = "";
                    continue;
                }
                _ => {}
            }
            match (section, key) {
                ("header" | "aliases", _) => {}
                ("rd", "REF") => cur_ref = Some(val.to_string()),
                ("rd", "CPN") => match cur_ref.take() {
                    Some(r) if !r.is_empty() => {
                        b.refs.insert(r, val.to_string());
                    }
                    _ => b
                        .warnings
                        .push(format!("{file}:{}: CPN without REF", i + 1)),
                },
                ("mpn", "CPN") => {
                    let e = b.parts.entry(val.to_string()).or_default();
                    e.cpn = val.to_string();
                    e.mfr.push(MfrPart::default());
                    cur_cpn = Some(val.to_string());
                }
                ("mpn", "MPN" | "VND" | "CHS") => {
                    let Some(m) = cur_cpn
                        .as_ref()
                        .and_then(|c| b.parts.get_mut(c))
                        .and_then(|p| p.mfr.last_mut())
                    else {
                        b.warnings
                            .push(format!("{file}:{}: {key} without CPN", i + 1));
                        continue;
                    };
                    match key {
                        "MPN" => m.mpn = val.to_string(),
                        "VND" => m.vendor = val.to_string(),
                        _ => m.chosen = val == "1",
                    }
                }
                ("cp", "CPN") => {
                    let e = b.parts.entry(val.to_string()).or_default();
                    e.cpn = val.to_string();
                    cur_cpn = Some(val.to_string());
                }
                ("cp", "IPN" | "DSC" | "PKG") => {
                    let Some(p) = cur_cpn.as_ref().and_then(|c| b.parts.get_mut(c)) else {
                        b.warnings
                            .push(format!("{file}:{}: {key} without CPN", i + 1));
                        continue;
                    };
                    match key {
                        "IPN" => p.ipn = val.to_string(),
                        "PKG" => p.package = val.to_string(),
                        _ if !val.is_empty() => p.descriptions.push(val.to_string()),
                        _ => {}
                    }
                }
                // VPL_MPN, VPL_VND, QLF, QNT, ITEM and unknown records.
                _ => {}
            }
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_bom() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/odb/minimal/steps/pcb/boms/main/bom");
        let b = Bom::parse("bom", &std::fs::read_to_string(p).unwrap());
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        assert_eq!(b.refs.len(), 3);
        let r1 = b.part_of("R1").unwrap();
        assert_eq!(r1.cpn, "CP-1001");
        assert_eq!(r1.ipn, "IPN-10K");
        assert_eq!(r1.descriptions, vec!["RES 10K 1% 0603", "Thick film"]);
        // The chosen alternate wins over the first.
        let m = r1.mfr_part().unwrap();
        assert_eq!(
            (m.mpn.as_str(), m.vendor.as_str()),
            ("RC0603FR-0710KL", "YAGEO")
        );
        // Without CHS 1 the first is taken.
        let u1 = b.part_of("U1").unwrap();
        assert_eq!(u1.mfr_part().unwrap().mpn, "BSS138");
        assert_eq!(b.part_of("C1").unwrap().mfr_part(), None);
        assert!(b.part_of("C9").is_none());
    }

    #[test]
    fn broken_lines_warn_and_never_panic() {
        let b = Bom::parse(
            "x",
            "RD_CPN\nCPN 1\nCP\nDSC a\nCPN_MPN\nMPN\nFILE_END\nREF X",
        );
        assert_eq!(b.warnings.len(), 3, "{:?}", b.warnings);
        for s in ["", "CP\n", "CPN_MPN\nCPN", "RD_CPN\nREF\nCPN", "\u{0}\u{1}"] {
            let _ = Bom::parse("x", s);
        }
    }
}

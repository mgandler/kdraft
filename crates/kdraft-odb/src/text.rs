//! The two text forms of ODB++: structured text (`NAME=VALUE`, arrays
//! `NAME { ... }`) and line records. Units directives and number parsing.

use crate::error::{OdbError, R};

/// Units of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    Mm,
    Inch,
}

impl Units {
    pub fn parse(s: &str) -> Option<Units> {
        match s.trim().to_ascii_uppercase().as_str() {
            "MM" => Some(Units::Mm),
            "INCH" | "IN" => Some(Units::Inch),
            _ => None,
        }
    }

    /// A coordinate or distance in mm.
    pub fn mm(self, v: f64) -> f64 {
        match self {
            Units::Mm => v,
            Units::Inch => v * 25.4,
        }
    }

    /// A symbol size (mils or microns) in mm.
    pub fn size_mm(self, v: f64) -> f64 {
        match self {
            Units::Mm => v / 1000.0,
            Units::Inch => v * 0.0254,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Units::Mm => "MM",
            Units::Inch => "INCH",
        }
    }
}

/// A number as ODB++ writes it (decimal point, optional sign).
pub fn num(s: &str) -> Option<f64> {
    let v: f64 = s.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// A structured text value: a field or an array of records.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Field(String, String),
    Array(String, Vec<(String, String)>),
}

/// Parsed structured text file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Structured {
    pub items: Vec<Item>,
}

/// An array being read: name, fields, first line.
type OpenArray = (String, Vec<(String, String)>, usize);

impl Structured {
    pub fn parse(file: &str, text: &str) -> R<Structured> {
        let mut items = Vec::new();
        let mut open: Option<OpenArray> = None;
        for (i, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some((name, fields, start)) = open.as_mut() {
                if line == "}" {
                    let (n, f, _) = (std::mem::take(name), std::mem::take(fields), *start);
                    items.push(Item::Array(n, f));
                    open = None;
                    continue;
                }
                let (k, v) = split_kv(line).ok_or_else(|| {
                    OdbError::syntax(file, i + 1, format!("expected NAME=VALUE, found {line:?}"))
                })?;
                fields.push((k, v));
                continue;
            }
            if line == "{" {
                // `NAME` on the previous line, `{` alone (seen in some writers).
                if let Some(Item::Field(n, v)) = items.last() {
                    if v.is_empty() {
                        let n = n.clone();
                        items.pop();
                        open = Some((n, Vec::new(), i + 1));
                        continue;
                    }
                }
                return Err(OdbError::syntax(file, i + 1, "`{` without an array name"));
            }
            if let Some(name) = line.strip_suffix('{') {
                open = Some((name.trim().to_ascii_uppercase(), Vec::new(), i + 1));
                continue;
            }

            match split_kv(line) {
                Some((k, v)) => items.push(Item::Field(k, v)),
                // A bare word: an array name whose `{` follows on the next
                // line, or a value-less field.
                None => items.push(Item::Field(line.to_ascii_uppercase(), String::new())),
            }
        }
        if let Some((name, _, start)) = open {
            return Err(OdbError::syntax(
                file,
                start,
                format!("array {name} is not closed with }}"),
            ));
        }
        Ok(Structured { items })
    }

    /// First top-level field `key` (case-insensitive).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.items.iter().find_map(|i| match i {
            Item::Field(k, v) if k.eq_ignore_ascii_case(key) => Some(v.as_str()),
            _ => None,
        })
    }

    /// Arrays named `name`.
    pub fn arrays<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a [(String, String)]> + 'a {
        self.items.iter().filter_map(move |i| match i {
            Item::Array(n, f) if n.eq_ignore_ascii_case(name) => Some(f.as_slice()),
            _ => None,
        })
    }
}

/// A field of an array record.
pub fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn split_kv(line: &str) -> Option<(String, String)> {
    let i = line.find('=')?;
    Some((
        line[..i].trim().to_ascii_uppercase(),
        line[i + 1..].trim().to_string(),
    ))
}

/// The line, or nothing when it is a comment: a line whose first
/// non-blank character is `#` (spec, "Format Definition", p. 30). A `#`
/// later in a line is data: net names such as `RESET#1` keep it.
pub fn strip_comment(line: &str) -> &str {
    if line.trim_start().starts_with('#') {
        ""
    } else {
        line
    }
}

/// The `UNITS=` directive of a file, if any (first lines).
pub fn units_directive(text: &str) -> Option<Units> {
    for raw in text.lines() {
        let l = strip_comment(raw).trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("UNITS").or_else(|| l.strip_prefix("units")) {
            let v = rest.trim_start().strip_prefix('=')?;
            return Units::parse(v);
        }
    }
    None
}

/// A line record split into the main fields, the attribute part and the
/// ID (`... ;attrs;ID=n`). Quoted strings (single quotes) stay together.
#[derive(Debug, Clone, PartialEq)]
pub struct Record<'a> {
    pub fields: Vec<&'a str>,
    pub attrs: Option<&'a str>,
    pub id: Option<u64>,
}

pub fn record(line: &str) -> Record<'_> {
    // Split at `;` outside quotes.
    let mut parts: Vec<&str> = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in line.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&line[start..]);
    let main = parts.first().copied().unwrap_or("");
    let mut attrs = None;
    let mut id = None;
    for p in parts.iter().skip(1) {
        let t = p.trim();
        if let Some(v) = t.strip_prefix("ID=") {
            id = v.trim().parse().ok();
        } else if !t.is_empty() && attrs.is_none() {
            attrs = Some(t);
        }
    }
    Record {
        fields: tokens(main),
        attrs,
        id,
    }
}

/// Whitespace tokens; a single-quoted string is one token (quotes kept).
pub fn tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        if b[i] == b'\'' {
            i += 1;
            while i < b.len() && b[i] != b'\'' {
                i += 1;
            }
            i = (i + 1).min(b.len());
        } else {
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        out.push(&s[start..i]);
    }
    out
}

/// A quoted token without its quotes.
pub fn unquote(t: &str) -> &str {
    t.strip_prefix('\'')
        .map(|r| r.strip_suffix('\'').unwrap_or(r))
        .unwrap_or(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_arrays_and_fields() {
        let t = "UNITS=MM\nSTEP {\n COL=1\n NAME=PCB\n}\nLAYER {\nROW=2\n# comment\nNAME=TOP\n}\nJOB_NAME=x=y\n";
        let s = Structured::parse("matrix", t).unwrap();
        assert_eq!(s.get("units"), Some("MM"));
        assert_eq!(s.get("JOB_NAME"), Some("x=y"));
        let l: Vec<_> = s.arrays("LAYER").collect();
        assert_eq!(field(l[0], "name"), Some("TOP"));
        assert!(Structured::parse("m", "STEP {\nCOL=1\n").is_err());
        let e = Structured::parse("m", "STEP {\nnonsense\n}").unwrap_err();
        assert!(e.to_string().starts_with("m:2:"), "{e}");
        // `{` on its own line.
        let s = Structured::parse("m", "TOOLS\n{\nNUM=1\n}\n").unwrap();
        assert_eq!(s.arrays("TOOLS").count(), 1);
    }

    #[test]
    fn records_quotes_attrs_ids() {
        let r = record("T 1 2 standard P 0 0.1 0.1 1 'a;b #c' 0;3=1,4;ID=17");
        assert_eq!(r.fields[9], "'a;b #c'");
        assert_eq!(r.attrs, Some("3=1,4"));
        assert_eq!(r.id, Some(17));
        let r = record("P 1 2 0 P 0 8 30.0;;ID=7205");
        assert_eq!(r.attrs, None);
        assert_eq!(r.id, Some(7205));
        assert_eq!(unquote("'x y'"), "x y");
        assert_eq!(strip_comment("A 'x#y' # c"), "A 'x#y' # c");
        assert_eq!(strip_comment("  # CMP 0"), "");
        assert_eq!(strip_comment("NET RST_#1"), "NET RST_#1");
    }

    #[test]
    fn units() {
        assert_eq!(Units::Inch.mm(1.0), 25.4);
        assert!((Units::Inch.size_mm(10.0) - 0.254).abs() < 1e-12);
        assert!((Units::Mm.size_mm(250.0) - 0.25).abs() < 1e-12);
        assert_eq!(units_directive("#x\nUNITS=MM\nF 1"), Some(Units::Mm));
        assert_eq!(units_directive("F 1\n"), None);
    }
}

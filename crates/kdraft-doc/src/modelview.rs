//! STEP models in a document: model sources next to the board source,
//! `(source (board ...) (model (id "m1") (file "case.step") (hash "...")))`,
//! and model views, views of `kind model` with their options in the view:
//! `(model "m1" (orientation isometric) (style hidden) (method mesh)
//! (nodes "asm/part_1" ...) (widths 0.35 0.18))`; everything but the
//! reference optional.

use kdraft_sexpr::Value;

use crate::model::{Document, View};

pub const MODEL: &str = "model";

/// A STEP file the document draws from.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSource {
    pub id: String,
    /// Relative to the document's folder, `/`-separated.
    pub file: String,
    /// blake3 of the file when last read.
    pub hash: Option<String>,
}

impl ModelSource {
    fn from_value(v: &Value) -> Option<ModelSource> {
        let get = |h: &str| {
            v.args()
                .iter()
                .find(|c| c.is(h))
                .and_then(|c| c.args().first())
                .and_then(Value::atom_text)
                .map(str::to_string)
        };
        Some(ModelSource {
            id: get("id")?,
            file: get("file")?,
            hash: get("hash"),
        })
    }

    fn to_value(&self) -> Value {
        let mut o = vec![
            Value::sym(MODEL),
            Value::list([Value::sym("id"), Value::str(&self.id)]),
            Value::list([Value::sym("file"), Value::str(&self.file)]),
        ];
        if let Some(h) = &self.hash {
            o.push(Value::list([Value::sym("hash"), Value::str(h)]));
        }
        Value::list(o)
    }
}

impl Document {
    /// The model sources, in file order.
    pub fn models(&self) -> Vec<ModelSource> {
        self.source
            .extra
            .iter()
            .filter(|v| v.is(MODEL))
            .filter_map(ModelSource::from_value)
            .collect()
    }

    pub fn model(&self, id: &str) -> Option<ModelSource> {
        self.models().into_iter().find(|m| m.id == id)
    }

    /// Adds or replaces (same id) a model source.
    pub fn set_model(&mut self, m: &ModelSource) {
        let v = m.to_value();
        match self
            .source
            .extra
            .iter()
            .position(|x| x.is(MODEL) && ModelSource::from_value(x).is_some_and(|o| o.id == m.id))
        {
            Some(i) => self.source.extra[i] = v,
            None => self.source.extra.push(v),
        }
    }

    pub fn remove_model(&mut self, id: &str) {
        self.source
            .extra
            .retain(|x| !(x.is(MODEL) && ModelSource::from_value(x).is_some_and(|o| o.id == id)));
    }

    /// Whether the document has a board source.
    pub fn has_board(&self) -> bool {
        !self.source.board.is_empty()
    }
}

pub const ORIENTATIONS: [&str; 11] = [
    "front",
    "back",
    "left",
    "right",
    "top",
    "bottom",
    "isometric",
    "dimetric",
    // The same two cameras from underneath, which is not the same as a
    // mirrored view from above: the faces seen are the ones facing down
    // (see `docs/STEP.md`).
    "isometric_below",
    "dimetric_below",
    "free",
];

/// An orientation as a view's name shows it: `ISOMETRIC BELOW`.
pub fn orientation_label(o: &str) -> String {
    o.replace('_', " ").to_uppercase()
}

pub const STYLES: [&str; 4] = ["visible", "hidden", "shaded", "shaded_edges"];

/// Options of a model view.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelView {
    /// The model source's id.
    pub model: String,
    pub orientation: String,
    /// Free orientation, degrees.
    pub azimuth: f64,
    pub elevation: f64,
    /// `visible` lines, visible plus `hidden` (dashed), `shaded`,
    /// `shaded_edges`.
    pub style: String,
    /// `mesh` or `exact`; `None`: chosen by size.
    pub method: Option<String>,
    /// Paths of the assembly nodes shown; `None`: all.
    pub nodes: Option<Vec<String>>,
    /// Visible and hidden line widths, mm.
    pub widths: (f64, f64),
    pub extra: Vec<Value>,
}

impl Default for ModelView {
    fn default() -> Self {
        ModelView {
            model: String::new(),
            orientation: "isometric".into(),
            azimuth: 30.0,
            elevation: 20.0,
            style: "visible".into(),
            method: None,
            nodes: None,
            widths: (0.35, 0.18),
            extra: Vec::new(),
        }
    }
}

impl ModelView {
    pub fn from_value(v: &Value) -> ModelView {
        let mut m = ModelView::default();
        let mut args = v.args().iter();
        if let Some(r) = args.next().and_then(Value::atom_text) {
            m.model = r.to_string();
        }
        for c in args {
            let a0 = c.args().first().and_then(Value::atom_text);
            let ok = match (c.head(), a0) {
                (Some("orientation"), Some(s)) if ORIENTATIONS.contains(&s) || s == "section" => {
                    m.orientation = s.into();
                    true
                }
                (Some("free"), _) => match (c.f64_at(1), c.f64_at(2)) {
                    (Ok(a), Ok(e)) if a.is_finite() && e.is_finite() => {
                        m.azimuth = a;
                        m.elevation = e.clamp(-90.0, 90.0);
                        true
                    }
                    _ => false,
                },
                (Some("style"), Some(s)) if STYLES.contains(&s) => {
                    m.style = s.into();
                    true
                }
                (Some("method"), Some(s)) if s == "mesh" || s == "exact" => {
                    m.method = Some(s.into());
                    true
                }
                (Some("nodes"), _) => {
                    m.nodes = Some(
                        c.args()
                            .iter()
                            .filter_map(Value::atom_text)
                            .map(str::to_string)
                            .collect(),
                    );
                    true
                }
                (Some("widths"), _) => match (c.f64_at(1), c.f64_at(2)) {
                    (Ok(a), Ok(b)) if a > 0.0 && b > 0.0 && a < 10.0 && b < 10.0 => {
                        m.widths = (a, b);
                        true
                    }
                    _ => false,
                },
                _ => false,
            };
            if !ok {
                m.extra.push(c.clone());
            }
        }
        m
    }

    /// Canonical node; values equal to the defaults are left out.
    pub fn to_value(&self) -> Value {
        let d = ModelView::default();
        let num = |v: f64| Value::num(v).unwrap_or_else(|_| Value::int(0));
        let mut o = vec![Value::sym(MODEL), Value::str(&self.model)];
        if self.orientation != d.orientation {
            o.push(Value::list([
                Value::sym("orientation"),
                Value::sym(&self.orientation),
            ]));
        }
        if self.orientation == "free" {
            o.push(Value::list([
                Value::sym("free"),
                num(self.azimuth),
                num(self.elevation),
            ]));
        }
        if self.style != d.style {
            o.push(Value::list([Value::sym("style"), Value::sym(&self.style)]));
        }
        if let Some(m) = &self.method {
            o.push(Value::list([Value::sym("method"), Value::sym(m)]));
        }
        if let Some(n) = &self.nodes {
            let mut l = vec![Value::sym("nodes")];
            l.extend(n.iter().map(Value::str));
            o.push(Value::list(l));
        }
        if self.widths != d.widths {
            o.push(Value::list([
                Value::sym("widths"),
                num(self.widths.0),
                num(self.widths.1),
            ]));
        }
        o.extend(self.extra.iter().cloned());
        Value::list(o)
    }

    pub fn shows_hidden(&self) -> bool {
        self.style == "hidden"
    }

    pub fn shaded(&self) -> bool {
        self.style.starts_with("shaded")
    }

    pub fn lines(&self) -> bool {
        self.style != "shaded"
    }
}

impl View {
    /// The model view options (views of kind `model`).
    pub fn model_view(&self) -> Option<ModelView> {
        self.extra
            .iter()
            .find(|v| v.is(MODEL))
            .map(ModelView::from_value)
    }

    pub fn set_model_view(&mut self, m: &ModelView) {
        let at = self.extra.iter().position(|v| v.is(MODEL));
        self.extra.retain(|v| !v.is(MODEL));
        let i = at.unwrap_or(self.extra.len()).min(self.extra.len());
        self.extra.insert(i, m.to_value());
    }
}

pub const SECTION: &str = "section";

/// A section view (a model view whose orientation is `section`): cut at
/// a plane given by a line in its parent model view's drawing plane.
/// `(section (parent "id") (from x y) (to x y) (letter "A") (flip yes)
/// (offset d) (exclude "asm/screw_1" ...) (hatch 2.5))`.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// The parent model view.
    pub parent: String,
    /// The cutting line, in the parent's drawing plane (mm at 1:1, x
    /// right, y up).
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub letter: String,
    /// Seen from the other side (the default looks to the left of
    /// from -> to).
    pub flip: bool,
    /// The plane moved along its normal, mm.
    pub offset: f64,
    /// Node paths drawn whole, not cut.
    pub exclude: Vec<String>,
    /// Hatch spacing on paper, mm.
    pub hatch: f64,
    /// Colour of this section's cutting-line mark on the parent view
    /// (line, ends, arrows and letters together); `None`: the
    /// document's `section_color`.
    pub color: Option<crate::style::Rgba>,
    pub extra: Vec<Value>,
}

pub const HATCH_DEFAULT: f64 = 2.5;

impl Default for Section {
    fn default() -> Self {
        Section {
            parent: String::new(),
            from: [0.0, 0.0],
            to: [1.0, 0.0],
            letter: "A".into(),
            flip: false,
            offset: 0.0,
            color: None,
            exclude: Vec::new(),
            hatch: HATCH_DEFAULT,
            extra: Vec::new(),
        }
    }
}

impl Section {
    pub fn from_value(v: &Value) -> Section {
        let mut s = Section::default();
        for c in v.args() {
            let a0 = c.args().first().and_then(Value::atom_text);
            let pt = || match (c.f64_at(1), c.f64_at(2)) {
                (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => Some([x, y]),
                _ => None,
            };
            let ok = match (c.head(), a0) {
                (Some("parent"), Some(p)) => {
                    s.parent = p.to_string();
                    true
                }
                (Some("from"), _) => pt().map(|p| s.from = p).is_some(),
                (Some("to"), _) => pt().map(|p| s.to = p).is_some(),
                (Some("letter"), Some(l)) if !l.is_empty() => {
                    s.letter = l.to_string();
                    true
                }
                (Some("flip"), Some(f)) => {
                    s.flip = f == "yes";
                    true
                }
                (Some("offset"), _) => match c.f64_at(1) {
                    Ok(d) if d.is_finite() => {
                        s.offset = d;
                        true
                    }
                    _ => false,
                },
                (Some("exclude"), _) => {
                    s.exclude = c
                        .args()
                        .iter()
                        .filter_map(Value::atom_text)
                        .map(str::to_string)
                        .collect();
                    true
                }
                (Some("hatch"), _) => match c.f64_at(1) {
                    Ok(h) if h > 0.0 && h < 50.0 => {
                        s.hatch = h;
                        true
                    }
                    _ => false,
                },
                (Some("color"), Some(t)) => match crate::style::Rgba::parse(t) {
                    Some(c) => {
                        s.color = Some(c);
                        true
                    }
                    None => false,
                },
                _ => false,
            };
            if !ok {
                s.extra.push(c.clone());
            }
        }
        s
    }

    pub fn to_value(&self) -> Value {
        let num = |v: f64| Value::num(v).unwrap_or_else(|_| Value::int(0));
        let mut o = vec![
            Value::sym(SECTION),
            Value::list([Value::sym("parent"), Value::str(&self.parent)]),
            Value::list([Value::sym("from"), num(self.from[0]), num(self.from[1])]),
            Value::list([Value::sym("to"), num(self.to[0]), num(self.to[1])]),
            Value::list([Value::sym("letter"), Value::str(&self.letter)]),
        ];
        if self.flip {
            o.push(Value::list([Value::sym("flip"), Value::sym("yes")]));
        }
        if self.offset != 0.0 {
            o.push(Value::list([Value::sym("offset"), num(self.offset)]));
        }
        if !self.exclude.is_empty() {
            let mut l = vec![Value::sym("exclude")];
            l.extend(self.exclude.iter().map(Value::str));
            o.push(Value::list(l));
        }
        if self.hatch != HATCH_DEFAULT {
            o.push(Value::list([Value::sym("hatch"), num(self.hatch)]));
        }
        if let Some(c) = self.color {
            o.push(Value::list([
                Value::sym("color"),
                Value::str(c.to_string()),
            ]));
        }
        o.extend(self.extra.iter().cloned());
        Value::list(o)
    }

    /// The cutting line moved by the offset along its normal (towards the
    /// viewing side), in the parent's drawing plane.
    pub fn line(&self) -> ([f64; 2], [f64; 2]) {
        let n = self.normal2();
        let d = [n[0] * self.offset, n[1] * self.offset];
        (
            [self.from[0] + d[0], self.from[1] + d[1]],
            [self.to[0] + d[0], self.to[1] + d[1]],
        )
    }

    /// The viewing direction in the parent's drawing plane: the left
    /// normal of from -> to, or the right one when flipped.
    pub fn normal2(&self) -> [f64; 2] {
        let (dx, dy) = (self.to[0] - self.from[0], self.to[1] - self.from[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1e-12);
        let n = [-dy / l, dx / l];
        if self.flip {
            [-n[0], -n[1]]
        } else {
            n
        }
    }
}

impl View {
    /// The section definition of a section view.
    pub fn section(&self) -> Option<Section> {
        self.extra
            .iter()
            .find(|v| v.is(SECTION))
            .map(Section::from_value)
    }

    pub fn set_section(&mut self, s: &Section) {
        let at = self.extra.iter().position(|v| v.is(SECTION));
        self.extra.retain(|v| !v.is(SECTION));
        let i = at.unwrap_or(self.extra.len()).min(self.extra.len());
        self.extra.insert(i, s.to_value());
    }
}

/// The next free section letter of a document: A ... Z, then AA, AB ...;
/// I, O, Q are skipped (ISO practice, they read as numbers).
pub fn next_letter(doc: &Document) -> String {
    let used: Vec<String> = doc
        .pages
        .iter()
        .flat_map(|p| p.views())
        .filter_map(|v| v.section().map(|s| s.letter))
        .collect();
    let letters: Vec<char> = ('A'..='Z').filter(|c| !"IOQ".contains(*c)).collect();
    let k = letters.len();
    // A, B, ... Z, AA, AB ...: bijective base 23.
    (1usize..)
        .map(|mut i| {
            let mut s = Vec::new();
            while i > 0 {
                i -= 1;
                s.push(letters[i % k]);
                i /= k;
            }
            s.iter().rev().collect::<String>()
        })
        .find(|l| !used.contains(l))
        .unwrap_or_else(|| "A".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_round_trip() {
        let m = ModelView {
            model: "m1".into(),
            orientation: "free".into(),
            azimuth: 12.5,
            elevation: -10.0,
            style: "hidden".into(),
            method: Some("exact".into()),
            nodes: Some(vec!["asm/a".into(), "asm/b c".into()]),
            widths: (0.5, 0.25),
            extra: Vec::new(),
        };
        let v = m.to_value();
        assert_eq!(ModelView::from_value(&v), m);
        let d = ModelView {
            model: "m2".into(),
            ..Default::default()
        };
        assert_eq!(d.to_value().args().len(), 1);
        // Bad values are kept as unknown children, not applied.
        let bad = Value::list([
            Value::sym(MODEL),
            Value::str("m"),
            Value::list([Value::sym("style"), Value::sym("wireframe")]),
        ]);
        let r = ModelView::from_value(&bad);
        assert_eq!(r.style, "visible");
        assert_eq!(r.extra.len(), 1);
    }

    #[test]
    fn section_round_trip_and_letters() {
        let s = Section {
            parent: "v1".into(),
            from: [1.5, -2.0],
            to: [10.0, -2.0],
            letter: "B".into(),
            flip: true,
            offset: 0.75,
            exclude: vec!["asm/screw_1".into()],
            hatch: 3.0,
            color: Some(crate::style::Rgba::rgb(0xC6, 0x28, 0x28)),
            extra: Vec::new(),
        };
        assert_eq!(Section::from_value(&s.to_value()), s);
        // A colour that is not one is kept as an unknown node, not lost.
        let odd = Value::list([
            Value::sym(SECTION),
            Value::list([Value::sym("parent"), Value::str("v1")]),
            Value::list([Value::sym("color"), Value::str("bright red")]),
        ]);
        let r = Section::from_value(&odd);
        assert_eq!(r.color, None);
        assert_eq!(r.extra.len(), 1);
        let d = Section {
            parent: "v".into(),
            ..Default::default()
        };
        assert_eq!(Section::from_value(&d.to_value()), d);
        // Left of from -> to, the other way when flipped.
        assert_eq!(d.normal2(), [-0.0, 1.0]);
        assert_eq!(
            Section {
                flip: true,
                ..d.clone()
            }
            .normal2(),
            [0.0, -1.0]
        );
        let o = Section {
            offset: 2.0,
            ..d.clone()
        };
        assert_eq!(o.line().0, [0.0, 2.0]);
        // A document: old files read unchanged, a section view round trips.
        let text = "(kdraft (version 1) (source (board \"\")) (page (id \"p\") (size A3 420 297) (view (id \"v2\") (kind model) (side front) (scale 1) (at 0 0) (layers) (model \"m1\" (orientation section)) (section (parent \"v1\") (from 0 0) (to 10 0) (letter \"A\")))))";
        let doc = Document::parse(text).unwrap();
        let v = doc.pages[0].views().next().unwrap();
        assert_eq!(v.section().unwrap().letter, "A");
        assert_eq!(v.model_view().unwrap().orientation, "section");
        let back = Document::parse(&doc.to_text().unwrap()).unwrap();
        assert_eq!(back, doc);
        assert_eq!(next_letter(&doc), "B");
    }

    #[test]
    fn model_sources_in_the_document() {
        let mut d = Document::parse("(kdraft (version 1) (source (board \"\")))").unwrap();
        assert!(!d.has_board());
        d.set_model(&ModelSource {
            id: "m1".into(),
            file: "case.step".into(),
            hash: Some("ab".into()),
        });
        d.set_model(&ModelSource {
            id: "m2".into(),
            file: "lid.stp".into(),
            hash: None,
        });
        let t = d.to_text().unwrap();
        let back = Document::parse(&t).unwrap();
        // No board: the source holds the models only.
        assert!(!t.contains("(board"), "{t}");
        assert_eq!(back.to_text().unwrap(), t);
        assert_eq!(back.models().len(), 2);
        assert_eq!(back.model("m1").unwrap().file, "case.step");
        let mut b = back.clone();
        b.remove_model("m1");
        assert_eq!(b.models().len(), 1);
    }
}

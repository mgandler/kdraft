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

pub const ORIENTATIONS: [&str; 9] = [
    "front",
    "back",
    "left",
    "right",
    "top",
    "bottom",
    "isometric",
    "dimetric",
    "free",
];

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
                (Some("orientation"), Some(s)) if ORIENTATIONS.contains(&s) => {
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

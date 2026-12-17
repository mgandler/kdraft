//! `view.place_layers`: one view per board layer on one page, side by
//! side, not linked to each other. The counterpart of
//! [`crate::layer_pages`] for layers that should stand on the same page:
//! each view can be moved, scaled and turned on its own.
//!
//! The views share one scale, the largest standard scale at which they
//! fit the drawing area as a grid, and stand in the middle of the grid's
//! cells. A layer view's own label names its layer ("LAYER F.Cu   SCALE
//! 2:1"), so nothing else is added. [`plan`] works out the grid without
//! changing anything, for the editor's summary line.

use kdraft_board::geom::Point;
use kdraft_doc::{DrillMarks, Id, Item, View, ViewKind, ViewSide};
use serde::Deserialize;

use crate::error::{EngineError, R};
use crate::registry::Outcome;
use crate::session::{Selection, Session};

/// Space between the views of the grid, sheet mm.
const GAP: f64 = 8.0;
/// Room below a view for its label, sheet mm.
const LABEL: f64 = 7.0;

/// Arguments of `view.place_layers`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceArgs {
    pub page: Option<String>,
    pub layers: Option<Vec<String>>,
    pub set: Option<String>,
    pub common: Option<Vec<String>>,
    /// Scale of every view (default: the largest standard scale at which
    /// all fit the drawing area).
    pub scale: Option<f64>,
    /// Views per row (default: what gives the largest scale).
    pub columns: Option<usize>,
}

/// What `view.place_layers` would do.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub page: usize,
    pub layers: Vec<String>,
    pub common: Vec<String>,
    pub columns: usize,
    pub rows: usize,
    pub scale: f64,
    /// Whether the grid fits the drawing area at this scale.
    pub fits: bool,
    /// Centre of each view, in the order of `layers`.
    pub at: Vec<Point>,
    /// Size of one view on the sheet, mm.
    pub size: (f64, f64),
}

impl Plan {
    /// One line for the editor and the command's message.
    pub fn summary(&self) -> String {
        let n = self.layers.len();
        let mut s = format!(
            "{n} layer view{} on page {} at {}, not linked",
            if n == 1 { "" } else { "s" },
            self.page + 1,
            kdraft_render::view::ratio(self.scale),
        );
        if n > 1 {
            s.push_str(&format!(" ({} x {})", self.columns, self.rows));
        }
        if !self.fits {
            s.push_str("; they do not fit the drawing area at this scale");
        }
        s
    }
}

/// The grid for `n` views of `w` x `h` board mm in an area of `aw` x `ah`
/// sheet mm: columns, rows, scale and whether it fits. With no scale
/// given, the largest standard scale over all column counts (then the
/// fewest empty cells, then the fewest rows); with a scale given, as many
/// columns as fit.
fn grid(
    n: usize,
    (w, h): (f64, f64),
    (aw, ah): (f64, f64),
    label: f64,
    scale: Option<f64>,
    columns: Option<usize>,
) -> (usize, usize, f64, bool) {
    let rows_of = |c: usize| n.div_ceil(c);
    let cell = |c: usize| {
        let r = rows_of(c) as f64;
        let c = c as f64;
        (
            (aw - GAP * (c - 1.0)) / c,
            (ah - GAP * (r - 1.0)) / r - label,
        )
    };
    let fits = |c: usize, s: f64| {
        let (cw, ch) = cell(c);
        w * s <= cw && h * s <= ch
    };
    let cols: Vec<usize> = match columns {
        Some(c) => vec![c.clamp(1, n)],
        None => (1..=n).collect(),
    };
    if let Some(s) = scale {
        let c = cols
            .iter()
            .copied()
            .filter(|c| fits(*c, s))
            .max()
            .unwrap_or_else(|| columns.map_or(1, |c| c.clamp(1, n)));
        return (c, rows_of(c), s, fits(c, s));
    }
    let best = cols
        .iter()
        .filter_map(|&c| {
            let (cw, ch) = cell(c);
            kdraft_doc::choose_scale(w, h, cw, ch).map(|s| (c, s))
        })
        .max_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then((b.0 * rows_of(b.0)).cmp(&(a.0 * rows_of(a.0))))
                .then(rows_of(b.0).cmp(&rows_of(a.0)))
        });
    match best {
        Some((c, s)) => (c, rows_of(c), s, true),
        None => {
            // Nothing fits even at the smallest standard scale: a square
            // grid at that scale, for the user to sort out.
            let c = columns.map_or((n as f64).sqrt().ceil() as usize, |c| c.clamp(1, n));
            (c, rows_of(c), kdraft_doc::STANDARD_SCALES[0], false)
        }
    }
}

/// Works out the views and their places; changes nothing.
pub fn plan(s: &mut Session, a: &PlaceArgs) -> R<Plan> {
    let board = s
        .board_arc()
        .ok_or_else(|| EngineError::invalid("open a board first: the layer names come from it"))?;
    let layers = crate::layer_pages::resolve_layers(&board, a.layers.as_ref(), a.set.as_deref())?;
    let common = a
        .common
        .clone()
        .unwrap_or_else(|| vec!["Edge.Cuts".to_string()]);
    let page = crate::commands::page_arg(s, a.page.as_deref())?;
    let scale = a
        .scale
        .map(|v| crate::commands::positive(v, "scale"))
        .transpose()?;
    if a.columns == Some(0) {
        return Err(EngineError::invalid("columns must be at least 1"));
    }
    let bb = s.board_box();
    let area = s.drawing_area(page).unwrap_or_else(|| {
        let p = &s.doc().pages[page].size;
        kdraft_board::geom::BBox {
            min: Point::new(10.0, 10.0),
            max: Point::new(p.width - 10.0, p.height - 10.0),
        }
    });
    let cap = LABEL;
    let (columns, rows, scale, fits) = grid(
        layers.len(),
        (bb.width(), bb.height()),
        (area.width(), area.height()),
        cap,
        scale,
        a.columns,
    );
    let (cw, ch) = (area.width() / columns as f64, area.height() / rows as f64);
    let at = (0..layers.len())
        .map(|k| {
            let (c, r) = (k % columns, k / columns);
            Point::new(
                area.min.x + (c as f64 + 0.5) * cw,
                area.min.y + (r as f64 + 0.5) * ch - cap / 2.0,
            )
        })
        .collect();
    Ok(Plan {
        page,
        layers,
        common,
        columns,
        rows,
        scale,
        fits,
        at,
        size: (bb.width() * scale, bb.height() * scale),
    })
}

/// `view.place_layers`.
pub fn run(s: &mut Session, a: PlaceArgs) -> R<Outcome> {
    let plan = plan(s, &a)?;
    let mut d = s.doc().clone();
    let mut created = Vec::new();
    let mut views = Vec::new();
    for (layer, at) in plan.layers.iter().zip(&plan.at) {
        let mut ls = vec![layer.clone()];
        ls.extend(plan.common.iter().filter(|c| *c != layer).cloned());
        let v = View {
            id: Id::new_v4(),
            kind: ViewKind::Layer,
            side: ViewSide::Front,
            scale: plan.scale,
            rotation: 0.0,
            at: *at,
            layers: ls,
            crop: None,
            parent: None,
            style: None,
            frame: false,
            drill_marks: Some(DrillMarks::default_for(&ViewKind::Layer)),
            render: None,
            assembly: Default::default(),
            label: Default::default(),
            extra: vec![],
        };
        let vid = v.id.clone();
        d.pages[plan.page].items.push(Item::View(v));
        created.push(vid.clone());
        views.push(vid);
    }
    let pid = d.pages[plan.page].id.clone();
    s.set_doc(d);
    s.selection = Selection {
        page: Some(pid),
        items: views,
    };
    Ok(Outcome::created(created).msg(format!("Placed {}", plan.summary())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grid takes the column count that gives the largest scale.
    #[test]
    fn grid_takes_the_largest_scale() {
        // Four 50 x 40 boards in 380 x 240: 2 x 2 at 2:1 needs 208 x 174
        // (with gaps and captions), four in a row fit only at 1:1.
        assert_eq!(
            grid(4, (50.0, 40.0), (380.0, 240.0), LABEL, None, None),
            (2, 2, 2.0, true)
        );
        // One view: one cell.
        assert_eq!(
            grid(1, (50.0, 40.0), (380.0, 240.0), LABEL, None, None),
            (1, 1, 5.0, true)
        );
        // A wide, low area: one row.
        assert_eq!(
            grid(3, (50.0, 40.0), (380.0, 100.0), LABEL, None, None),
            (3, 1, 2.0, true)
        );
        // A scale given: as many columns as fit.
        assert_eq!(
            grid(4, (50.0, 40.0), (380.0, 240.0), LABEL, Some(1.0), None),
            (4, 1, 1.0, true)
        );
        assert_eq!(
            grid(4, (50.0, 40.0), (380.0, 240.0), LABEL, Some(1.0), Some(2)),
            (2, 2, 1.0, true)
        );
        // Nothing fits: said so, smallest scale.
        let (c, r, s, fits) = grid(4, (500.0, 400.0), (100.0, 100.0), LABEL, None, None);
        assert_eq!((c, r, s, fits), (2, 2, 0.5, false));
    }
}

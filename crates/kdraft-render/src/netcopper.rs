//! Copper drawn from the board file (tracks, vias, pads, zone fills) and
//! coloured by net group. Vector output throughout: strokes with round
//! ends for tracks, filled paths for pads and fills.

use std::collections::HashMap;

use kdraft_board::copper::{CopperItem, CopperShape};
use kdraft_board::geom::Affine;
use kdraft_board::outline::PolyItem;
use kdraft_board::Board;
use kdraft_doc::netgroup::{NetMode, NET_COLORS};
use kdraft_doc::{Document, View};

use crate::dl::{Color, Fill, Item, LineCap, LineJoin, Path, PathItem, Stroke};
use crate::page::SheetContext;

/// How a view colours copper by net.
#[derive(Debug, Clone, PartialEq)]
pub struct NetPaint {
    /// Nets drawn in a group colour.
    pub colors: HashMap<String, Color>,
    /// Colour of all other copper; `None` hides it. Not used when
    /// `layer_rest` is set.
    pub rest: Option<Color>,
    /// Other copper keeps the colour of its layer (overlay mode).
    pub layer_rest: bool,
}

impl NetPaint {
    /// The paint of a view with net colours on; `None` when they are off
    /// or the view shows no copper.
    pub fn for_view(
        v: &View,
        doc: &Document,
        board: &Board,
        ctx: &SheetContext,
    ) -> Option<NetPaint> {
        if !v.extra.iter().any(|x| x.is(NET_COLORS)) || !v.shows_copper() {
            return None;
        }
        let nc = v.net_colors();
        if nc.mode == NetMode::Off {
            return None;
        }
        let groups = doc.net_groups();
        let a = ctx.net_classes.assign(&groups, board.net_names());
        let mut colors = HashMap::new();
        for (net, gi) in &a.group_of {
            let g = &groups[*gi];
            if nc.shows(&g.name) {
                colors.insert(net.clone(), crate::graphic::color(g.color, 1.0));
            }
        }
        Some(NetPaint {
            colors,
            rest: (!nc.hide_rest).then(|| crate::graphic::color(nc.rest_color(), 1.0)),
            layer_rest: nc.mode.keeps_layer_color(),
        })
    }

    /// Colour of copper outside the coloured groups on a layer whose own
    /// colour is `layer`; `None` leaves it out.
    pub fn rest_for(&self, layer: Color) -> Option<Color> {
        if self.layer_rest {
            Some(layer)
        } else {
            self.rest
        }
    }

    /// Colour of copper of `net` on a layer whose own colour is `layer`:
    /// its group's, else the colour of other copper.
    pub fn color_of(&self, net: Option<&str>, layer: Color) -> Option<Color> {
        self.group_color(net).or_else(|| self.rest_for(layer))
    }

    /// Only the group colour (`None` for other copper).
    pub fn group_color(&self, net: Option<&str>) -> Option<Color> {
        net.and_then(|n| self.colors.get(n).copied())
    }
}

fn ring_path(p: &mut Path, ring: &[PolyItem]) {
    let mut started = false;
    for it in ring {
        match it {
            PolyItem::Point { at } => {
                if started {
                    p.line_to(*at);
                } else {
                    p.move_to(*at);
                    started = true;
                }
            }
            PolyItem::Arc { start, mid, end } => {
                if started {
                    p.line_to(*start);
                } else {
                    p.move_to(*start);
                    started = true;
                }
                p.arc3_to(*start, *mid, *end);
            }
        }
    }
    if started {
        p.close();
    }
}

/// Display items of one copper shape in `color`, board to sheet by `m`.
pub fn shape_items(s: &CopperShape, m: &Affine, color: Color) -> Option<Item> {
    let k = m.mean_scale();
    let stroke = |w: f64| Stroke {
        width: w * k,
        color,
        cap: LineCap::Round,
        join: LineJoin::Round,
        dash: None,
    };
    match s {
        CopperShape::Segment { a, b, width } => (*width > 0.0)
            .then(|| Item::stroked(Path::line(m.apply(*a), m.apply(*b)), stroke(*width))),
        CopperShape::Arc {
            start,
            mid,
            end,
            width,
        } => (*width > 0.0).then(|| {
            Item::stroked(
                Path::arc3(m.apply(*start), m.apply(*mid), m.apply(*end)),
                stroke(*width),
            )
        }),
        CopperShape::Disc { center, radius } => {
            (*radius > 0.0).then(|| Item::filled(Path::circle(m.apply(*center), radius * k), color))
        }
        CopperShape::Area { rings } => {
            let mut p = Path::new();
            for r in rings {
                ring_path(&mut p, r);
            }
            (!p.is_empty()).then(|| {
                Item::Path(PathItem {
                    path: p.transform(m),
                    stroke: None,
                    fill: Some(Fill {
                        color,
                        even_odd: true,
                    }),
                })
            })
        }
    }
}

/// Items of copper pieces, each coloured by `color_of` (skipped on `None`).
pub fn draw(
    items: &[CopperItem],
    m: &Affine,
    color_of: &dyn Fn(&CopperItem) -> Option<Color>,
) -> Vec<Item> {
    let mut out = Vec::new();
    for it in items {
        let Some(c) = color_of(it) else { continue };
        out.extend(it.shapes.iter().filter_map(|s| shape_items(s, m, c)));
    }
    out
}

/// The copper of `layer` in one colour.
pub fn layer_items(board: &Board, layer: &str, m: &Affine, color: Color) -> Vec<Item> {
    draw(&board.copper(layer), m, &|_| Some(color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kdraft_board::geom::{BBox, Point};

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(name)
    }

    /// Coverage raster of items at `px` pixels per mm over `area`.
    fn raster(items: &[Item], area: &BBox, px: f64) -> Vec<bool> {
        let fonts = crate::font::Fonts::load().unwrap();
        let t = crate::raster::Target {
            region: *area,
            px_per_mm: px,
            background: None,
        };
        let pm = crate::raster::render(items, &t, &fonts).unwrap();
        pm.pixels().iter().map(|c| c.alpha() > 127).collect()
    }

    /// Native F.Cu copper of the minimal KiCad 9 board against kicad-cli's
    /// recorded plot of the same layer (page coordinates equal board
    /// coordinates in that recording). Drill knock-outs of the plot are
    /// left out of both.
    #[test]
    fn native_copper_matches_recorded_plot() {
        let board = Board::load(fixture("kicad9-minimal.kicad_pcb")).unwrap();
        let svg = std::fs::read_to_string(fixture("kicad-cli-svg/F_Cu-mode0.svg")).unwrap();
        let doc = kdraft_plot::svg::parse(&svg).unwrap();
        let plot = crate::import::import(&doc, &Affine::IDENTITY);
        // Ink (black) and drill marks (white) apart.
        let (ink, knock) = crate::import::recolor(plot, Color::BLACK, 1.0);
        let native = layer_items(&board, "F.Cu", &Affine::IDENTITY, Color::BLACK);
        let area = BBox {
            min: Point::new(0.0, 0.0),
            max: Point::new(50.0, 30.0),
        };
        let px = 40.0;
        let a = raster(&ink, &area, px);
        let b = raster(&native, &area, px);
        // Drill marks: the plot's white knock-outs, and every hole of the
        // board (kicad-cli marks non-plated holes in black).
        let mut marks = knock;
        for h in board.holes() {
            marks.push(Item::filled(crate::native::hole_path(&h), Color::BLACK));
        }
        let holes = raster(&marks, &area, px);
        let (mut both, mut only_plot, mut only_native) = (0, 0, 0);
        for i in 0..a.len() {
            if holes[i] {
                continue;
            }
            match (a[i], b[i]) {
                (true, true) => both += 1,
                (true, false) => only_plot += 1,
                (false, true) => only_native += 1,
                _ => {}
            }
        }
        // Edges differ by anti-aliasing and the plot's polygonised
        // corners: allow 2 % of the copper area each way.
        let tol = both / 50;

        assert!(both > 1000, "{both}");
        assert!(only_plot <= tol, "plot only {only_plot} of {both}");
        assert!(only_native <= tol, "native only {only_native} of {both}");
    }
}

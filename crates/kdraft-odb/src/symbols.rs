//! Standard symbols (ODB++ specification Appendix A) as shapes centred at
//! the origin, in mm, y up. Sizes in a symbol name are mils or microns by
//! the units in effect (see `text::Units::size_mm`).
//!
//! Exact (lines and circular arcs): round, square, rectangles with rounded
//! or chamfered corners, oval, diamond, octagon, donuts, hexagons,
//! butterflies, triangle, half oval, the round thermals, hole, the home
//! plates without corner radii, dpack. Built with polygon booleans at
//! 0.5 um chord tolerance: the square, rectangular and oval thermals.
//! Polygonised: ellipse. Approximated (see docs/ODB.md): moire (ring
//! radii), cross and dogbone (bars without inside corner radii), corner
//! radii of the home plates.

use kdraft_board::geom::Point;

use crate::geom::{difference, union, Contour, Seg, Shape};
use crate::text::Units;

/// Known prefixes, longest first so that `s_ths` wins over `s`.
const PREFIXES: &[&str] = &[
    "oblong_ths",
    "radhplate",
    "donut_rc",
    "donut_sr",
    "dogbone",
    "fhplate",
    "rhplate",
    "donut_o",
    "donut_r",
    "donut_s",
    "sr_ths",
    "rc_ths",
    "rc_tho",
    "hplate",
    "dshape",
    "oval_h",
    "moire",
    "s_ths",
    "s_tho",
    "s_thr",
    "o_ths",
    "hex_l",
    "hex_s",
    "cross",
    "dpack",
    "rect",
    "oval",
    "hole",
    "null",
    "thr",
    "ths",
    "oct",
    "bfr",
    "bfs",
    "tri",
    "di",
    "el",
    "r",
    "s",
];

/// Corner style of rectangles: rounded or chamfered, with the corners
/// (1 top right, 2 top left, 3 bottom left, 4 bottom right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corners {
    pub chamfer: bool,
    pub size: f64,
    /// Corners 1..4.
    pub which: [bool; 4],
}

/// A parsed standard symbol name: prefix, numbers, corners, style letter.
#[derive(Debug, Clone, PartialEq)]
pub struct StdName {
    pub prefix: &'static str,
    pub nums: Vec<f64>,
    pub corners: Option<Corners>,
    /// `r` or `s` style of cross, dogbone and oblong thermals.
    pub style: Option<char>,
}

/// Parses a standard symbol name; `None` for user-defined names.
pub fn parse_name(name: &str) -> Option<StdName> {
    let lower = name.to_ascii_lowercase();
    let prefix = PREFIXES.iter().copied().find(|p| {
        lower.starts_with(p)
            && lower[p.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == '.')
            || (*p == "null" && lower.starts_with("null"))
    })?;
    let rest = &lower[prefix.len()..];
    if prefix == "hole" {
        // `hole<d>x<p>x<tp>x<tm>`: only the diameter matters here.
        let d: f64 = rest.split('x').next()?.parse().ok()?;
        return Some(StdName {
            prefix,
            nums: vec![d],
            corners: None,
            style: None,
        });
    }
    let mut nums = Vec::new();
    let mut corners: Option<Corners> = None;
    let mut style = None;
    let parts: Vec<&str> = rest.split('x').collect();
    let mut i = 0;
    while i < parts.len() {
        let p = parts[i];
        if p.is_empty() {
            i += 1;
            continue;
        }
        if let Some(v) = p
            .strip_prefix('r')
            .or_else(|| p.strip_prefix('c'))
            .filter(|v| !v.is_empty())
        {
            let chamfer = p.starts_with('c');
            let size: f64 = v.parse().ok()?;
            let mut which = [true; 4];
            if let Some(next) = parts
                .get(i + 1)
                .filter(|n| !n.is_empty() && n.bytes().all(|b| (b'1'..=b'4').contains(&b)))
            {
                which = [false; 4];
                for b in next.bytes() {
                    which[usize::from(b - b'1')] = true;
                }
                i += 1;
            }
            corners = Some(Corners {
                chamfer,
                size,
                which,
            });
        } else if p == "r" || p == "s" {
            style = p.chars().next();
        } else if let Some(v) = p.strip_prefix('r').or_else(|| p.strip_prefix('s')) {
            // `x[r|s]<ra>` of cross and dogbone: style then a radius.
            style = p.chars().next();
            nums.push(v.parse().ok()?);
        } else {
            nums.push(p.parse().ok()?);
        }
        i += 1;
    }
    Some(StdName {
        prefix,
        nums,
        corners,
        style,
    })
}

fn p(x: f64, y: f64) -> Point {
    Point::new(x, y)
}

/// A rectangle `w` x `h` centred at `c` with optional corner treatment.
pub fn rect_shape(c: Point, w: f64, h: f64, corners: Option<Corners>) -> Contour {
    let (hw, hh) = (w / 2.0, h / 2.0);
    let k = corners.map_or(0.0, |k| k.size.clamp(0.0, hw.min(hh)));
    let on = |i: usize| corners.is_some_and(|k| k.which[i]) && k > 0.0;
    let chamfer = corners.is_some_and(|k| k.chamfer);
    // Counter-clockwise from the right edge's bottom end: corners 1 (TR),
    // 2 (TL), 3 (BL), 4 (BR).
    let tr = p(c.x + hw, c.y + hh);
    let tl = p(c.x - hw, c.y + hh);
    let bl = p(c.x - hw, c.y - hh);
    let br = p(c.x + hw, c.y - hh);
    let mut start = p(br.x, br.y + if on(3) { k } else { 0.0 });
    let mut segs: Vec<Seg> = Vec::new();
    // (corner point, incoming direction unit, outgoing direction unit, id)
    let seq = [
        (tr, (0.0, 1.0), (-1.0, 0.0), 0),
        (tl, (-1.0, 0.0), (0.0, -1.0), 1),
        (bl, (0.0, -1.0), (1.0, 0.0), 2),
        (br, (1.0, 0.0), (0.0, 1.0), 3),
    ];
    for (q, din, dout, id) in seq {
        if on(id) {
            let a = p(q.x - din.0 * k, q.y - din.1 * k);
            let b = p(q.x + dout.0 * k, q.y + dout.1 * k);
            segs.push(Seg::Line(a));
            if chamfer {
                segs.push(Seg::Line(b));
            } else {
                let center = p(a.x + dout.0 * k, a.y + dout.1 * k);
                segs.push(Seg::Arc {
                    to: b,
                    center,
                    cw: false,
                });
            }
        } else {
            segs.push(Seg::Line(q));
        }
    }
    if !on(3) {
        start = br;
        // The last segment already ends at `br`.
    }
    segs.push(Seg::Line(start));
    Contour {
        island: true,
        start,
        segs,
    }
}

/// A stadium `w` x `h` centred at `c` (round on the short sides).
pub fn stadium(c: Point, w: f64, h: f64) -> Contour {
    if (w - h).abs() < 1e-12 {
        return Contour::circle(c, w / 2.0);
    }
    if w > h {
        let r = h / 2.0;
        let d = w / 2.0 - r;
        Contour {
            island: true,
            start: p(c.x + d, c.y - r),
            segs: vec![
                Seg::Arc {
                    to: p(c.x + d, c.y + r),
                    center: p(c.x + d, c.y),
                    cw: false,
                },
                Seg::Line(p(c.x - d, c.y + r)),
                Seg::Arc {
                    to: p(c.x - d, c.y - r),
                    center: p(c.x - d, c.y),
                    cw: false,
                },
                Seg::Line(p(c.x + d, c.y - r)),
            ],
        }
    } else {
        let r = w / 2.0;
        let d = h / 2.0 - r;
        Contour {
            island: true,
            start: p(c.x + r, c.y - d),
            segs: vec![
                Seg::Line(p(c.x + r, c.y + d)),
                Seg::Arc {
                    to: p(c.x - r, c.y + d),
                    center: p(c.x, c.y + d),
                    cw: false,
                },
                Seg::Line(p(c.x - r, c.y - d)),
                Seg::Arc {
                    to: p(c.x + r, c.y - d),
                    center: p(c.x, c.y - d),
                    cw: false,
                },
            ],
        }
    }
}

fn closed(points: &[Point]) -> Contour {
    let mut c = Contour::polygon(points);
    if let Some(f) = points.first() {
        c.segs.push(Seg::Line(*f));
    }
    c
}

/// A strip of width `gap` through the origin at `deg`, long enough to cut
/// a shape of radius `reach`.
fn gap_strip(deg: f64, gap: f64, reach: f64) -> Contour {
    let (s, c) = deg.to_radians().sin_cos();
    let (ux, uy) = (c, s);
    let (nx, ny) = (-s, c);
    let g = gap / 2.0;
    closed(&[
        p(nx * g, ny * g),
        p(ux * reach + nx * g, uy * reach + ny * g),
        p(ux * reach - nx * g, uy * reach - ny * g),
        p(-nx * g, -ny * g),
    ])
}

fn thermal_gaps(angle: f64, n: usize, gap: f64, reach: f64) -> Shape {
    let n = n.max(1);
    (0..n)
        .map(|k| gap_strip(angle + 360.0 * k as f64 / n as f64, gap, reach))
        .collect()
}

/// A ring shape minus spoke gaps.
fn cut_thermal(ring: Shape, angle: f64, n: usize, gap: f64, reach: f64) -> Shape {
    if n == 0 || gap <= 0.0 {
        return ring;
    }
    let mut out = ring;
    for g in thermal_gaps(angle, n, gap, reach) {
        out = difference(&out, &vec![g]);
    }
    out
}

/// Round thermal with rounded (`thr`) or square (`ths`) spoke ends:
/// annular segments between the gaps, built exactly from arcs.
fn round_thermal(od: f64, id: f64, angle: f64, n: usize, gap: f64, rounded: bool) -> Shape {
    let (ro, ri) = (od / 2.0, id / 2.0);
    if n == 0 || gap <= 0.0 {
        return vec![
            Contour::circle(Point::ORIGIN, ro),
            Contour::circle(Point::ORIGIN, ri).hole(),
        ];
    }
    let n = n.max(1);
    let step = 360.0 / n as f64;
    let g = gap / 2.0;
    let mut out = Vec::new();
    for k in 0..n {
        // Segment between gap k and gap k+1 (counter-clockwise).
        let a0 = (angle + step * k as f64).to_radians();
        let a1 = (angle + step * (k as f64 + 1.0)).to_radians();
        let pol = |r: f64, a: f64| p(r * a.cos(), r * a.sin());
        if rounded {
            let t = (ro - ri) / 2.0;
            let rm = (ro + ri) / 2.0;
            let off = ((g + t) / rm).clamp(-1.0, 1.0).asin();
            if a1 - a0 <= 2.0 * off {
                continue;
            }
            let (b0, b1) = (a0 + off, a1 - off);
            let c0 = pol(rm, b0);
            let c1 = pol(rm, b1);
            out.push(Contour {
                island: true,
                start: pol(ri, b0),
                segs: vec![
                    Seg::Arc {
                        to: pol(ro, b0),
                        center: c0,
                        cw: true,
                    },
                    Seg::Arc {
                        to: pol(ro, b1),
                        center: Point::ORIGIN,
                        cw: false,
                    },
                    Seg::Arc {
                        to: pol(ri, b1),
                        center: c1,
                        cw: true,
                    },
                    Seg::Arc {
                        to: pol(ri, b0),
                        center: Point::ORIGIN,
                        cw: true,
                    },
                ],
            });
        } else {
            let oo = (g / ro).clamp(-1.0, 1.0).asin();
            let oi = (g / ri.max(1e-12)).clamp(-1.0, 1.0).asin();
            if a1 - a0 <= 2.0 * oo {
                continue;
            }
            let inner_ok = ri > g && a1 - a0 > 2.0 * oi;
            let start = if inner_ok {
                pol(ri, a0 + oi)
            } else {
                // Gap wider than the hole: the inner edge is the gap line.
                p(
                    g * (a0 + std::f64::consts::FRAC_PI_2).cos(),
                    g * (a0 + std::f64::consts::FRAC_PI_2).sin(),
                )
            };
            let mut segs = vec![
                Seg::Line(pol(ro, a0 + oo)),
                Seg::Arc {
                    to: pol(ro, a1 - oo),
                    center: Point::ORIGIN,
                    cw: false,
                },
            ];
            if inner_ok {
                segs.push(Seg::Line(pol(ri, a1 - oi)));
                segs.push(Seg::Arc {
                    to: start,
                    center: Point::ORIGIN,
                    cw: true,
                });
            } else {
                segs.push(Seg::Line(p(
                    g * (a1 - std::f64::consts::FRAC_PI_2).cos(),
                    g * (a1 - std::f64::consts::FRAC_PI_2).sin(),
                )));
                segs.push(Seg::Line(start));
            }
            out.push(Contour {
                island: true,
                start,
                segs,
            });
        }
    }
    out
}

/// Number of thermal spokes (at most 36; real thermals have up to 8).
fn spokes(v: Option<f64>) -> usize {
    v.unwrap_or(4.0).clamp(0.0, 36.0) as usize
}

/// The shape of a standard symbol in mm (`units` converts the sizes).
/// `None` when the name is not a standard symbol or its parameters are
/// unusable.
pub fn shape(name: &str, units: Units) -> Option<Shape> {
    let n = parse_name(name)?;
    let v = |i: usize| n.nums.get(i).map(|x| units.size_mm(*x));
    let raw = |i: usize| n.nums.get(i).copied();
    let corners = n.corners.map(|mut c| {
        c.size = units.size_mm(c.size);
        c
    });
    let o = Point::ORIGIN;
    let s: Shape = match n.prefix {
        "r" | "hole" => vec![Contour::circle(o, v(0)? / 2.0)],
        "s" => vec![rect_shape(o, v(0)?, v(0)?, None)],
        "rect" => vec![rect_shape(o, v(0)?, v(1)?, corners)],
        "oval" => vec![stadium(o, v(0)?, v(1)?)],
        "di" => {
            let (w, h) = (v(0)? / 2.0, v(1)? / 2.0);
            vec![closed(&[p(w, 0.0), p(0.0, h), p(-w, 0.0), p(0.0, -h)])]
        }
        "oct" => {
            let (w, h, r) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?);
            vec![closed(&[
                p(w, -h + r),
                p(w, h - r),
                p(w - r, h),
                p(-w + r, h),
                p(-w, h - r),
                p(-w, -h + r),
                p(-w + r, -h),
                p(w - r, -h),
            ])]
        }
        "donut_r" => vec![
            Contour::circle(o, v(0)? / 2.0),
            Contour::circle(o, v(1)? / 2.0).hole(),
        ],
        "donut_s" => {
            let (od, id) = (v(0)?, v(1)?);
            let inner = corners.map(|mut c| {
                c.size = (c.size - (od - id) / 2.0).max(0.0);
                c
            });
            vec![
                rect_shape(o, od, od, corners),
                rect_shape(o, id, id, inner).hole(),
            ]
        }
        "donut_sr" => vec![
            rect_shape(o, v(0)?, v(0)?, None),
            Contour::circle(o, v(1)? / 2.0).hole(),
        ],
        "donut_rc" => {
            let (w, h, lw) = (v(0)?, v(1)?, v(2)?);
            let inner = corners.map(|mut c| {
                c.size = (c.size - lw).max(0.0);
                c
            });
            vec![
                rect_shape(o, w, h, corners),
                rect_shape(o, w - 2.0 * lw, h - 2.0 * lw, inner).hole(),
            ]
        }
        "donut_o" => {
            let (w, h, lw) = (v(0)?, v(1)?, v(2)?);
            vec![
                stadium(o, w, h),
                stadium(o, w - 2.0 * lw, h - 2.0 * lw).hole(),
            ]
        }
        "hex_l" => {
            let (w, h, r) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?);
            vec![closed(&[
                p(w, 0.0),
                p(w - r, h),
                p(-w + r, h),
                p(-w, 0.0),
                p(-w + r, -h),
                p(w - r, -h),
            ])]
        }
        "hex_s" => {
            let (w, h, r) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?);
            vec![closed(&[
                p(0.0, h),
                p(-w, h - r),
                p(-w, -h + r),
                p(0.0, -h),
                p(w, -h + r),
                p(w, h - r),
            ])]
        }
        "bfr" => {
            let r = v(0)? / 2.0;
            vec![
                Contour {
                    island: true,
                    start: o,
                    segs: vec![
                        Seg::Line(p(0.0, r)),
                        Seg::Arc {
                            to: p(-r, 0.0),
                            center: o,
                            cw: false,
                        },
                        Seg::Line(o),
                    ],
                },
                Contour {
                    island: true,
                    start: o,
                    segs: vec![
                        Seg::Line(p(0.0, -r)),
                        Seg::Arc {
                            to: p(r, 0.0),
                            center: o,
                            cw: false,
                        },
                        Seg::Line(o),
                    ],
                },
            ]
        }
        "bfs" => {
            let h = v(0)? / 2.0;
            vec![
                closed(&[o, p(0.0, h), p(-h, h), p(-h, 0.0)]),
                closed(&[o, p(0.0, -h), p(h, -h), p(h, 0.0)]),
            ]
        }
        "tri" => {
            let (b, h) = (v(0)? / 2.0, v(1)? / 2.0);
            vec![closed(&[p(-b, -h), p(b, -h), p(0.0, h)])]
        }
        "oval_h" => {
            let (w, h) = (v(0)?, v(1)?);
            let r = h / 2.0;
            let x = w / 2.0 - r;
            vec![Contour {
                island: true,
                start: p(-w / 2.0, -r),
                segs: vec![
                    Seg::Line(p(x, -r)),
                    Seg::Arc {
                        to: p(x, r),
                        center: p(x, 0.0),
                        cw: false,
                    },
                    Seg::Line(p(-w / 2.0, r)),
                    Seg::Line(p(-w / 2.0, -r)),
                ],
            }]
        }
        "el" => {
            let (a, b) = (v(0)? / 2.0, v(1)? / 2.0);
            let n_pts = 180;
            let pts: Vec<Point> = (0..n_pts)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n_pts as f64;
                    p(a * t.cos(), b * t.sin())
                })
                .collect();
            vec![closed(&pts)]
        }
        "thr" | "ths" => round_thermal(
            v(0)?,
            v(1)?,
            raw(2).unwrap_or(0.0),
            spokes(raw(3)),
            v(4).unwrap_or(0.0),
            n.prefix == "thr",
        ),
        "s_ths" | "s_tho" => {
            let (os, is) = (v(0)?, v(1)?);
            let inner = corners.map(|mut c| {
                c.size = (c.size - (os - is) / 2.0).max(0.0);
                c
            });
            let ring = vec![
                rect_shape(o, os, os, corners),
                rect_shape(o, is, is, inner).hole(),
            ];
            let angle = raw(2).unwrap_or(0.0);
            let spokes = spokes(raw(3));
            let gap = v(4).unwrap_or(0.0);
            if n.prefix == "s_tho" && (angle / 45.0).round() as i64 % 2 == 1 {
                // Open corners: the corner squares are removed.
                let lw = (os - is) / 2.0;
                let cut = |sx: f64, sy: f64| {
                    let c = p(sx * (os / 2.0 - lw / 2.0), sy * (os / 2.0 - lw / 2.0));
                    rect_shape(c, lw + gap, lw + gap, None)
                };
                let corners_cut: Shape = vec![
                    cut(1.0, 1.0),
                    cut(-1.0, 1.0),
                    cut(-1.0, -1.0),
                    cut(1.0, -1.0),
                ];
                let mut out = ring;
                for c in corners_cut {
                    out = difference(&out, &vec![c]);
                }
                out
            } else {
                cut_thermal(ring, angle, spokes, gap, os)
            }
        }
        "s_thr" => {
            // Four bars with round ends of width (os - is) / 2 along the
            // sides, the gaps at the corners.
            let (os, is) = (v(0)?, v(1)?);
            let lw = (os - is) / 2.0;
            let gap = v(4).unwrap_or(0.0);
            let m = (os + is) / 4.0;
            let half = (m - lw / 2.0 - gap / std::f64::consts::SQRT_2 / 2.0).max(0.0);
            let bar = |c: Point, horizontal: bool| {
                if horizontal {
                    stadium(c, 2.0 * half + lw, lw)
                } else {
                    stadium(c, lw, 2.0 * half + lw)
                }
            };
            let pieces = vec![
                bar(p(0.0, m), true),
                bar(p(0.0, -m), true),
                bar(p(m, 0.0), false),
                bar(p(-m, 0.0), false),
            ];
            let mut out: Shape = Vec::new();
            for pc in pieces {
                out = union(&out, &vec![pc]);
            }
            out
        }
        "sr_ths" => {
            let ring = vec![
                rect_shape(o, v(0)?, v(0)?, None),
                Contour::circle(o, v(1)? / 2.0).hole(),
            ];
            cut_thermal(
                ring,
                raw(2).unwrap_or(0.0),
                spokes(raw(3)),
                v(4).unwrap_or(0.0),
                v(0)?,
            )
        }
        "rc_ths" | "rc_tho" => {
            let (w, h) = (v(0)?, v(1)?);
            let angle = raw(2).unwrap_or(0.0);
            let spokes = spokes(raw(3));
            let gap = v(4).unwrap_or(0.0);
            // rc_ths<w>x<h>x<a>x<n>x<gap>x<air_gap> or, rounded,
            // x<gap>x<lw>xr<rad>x<corners>: the 6th number is the ring width.
            let lw = v(5).unwrap_or((w.min(h)) / 4.0);
            let inner = corners.map(|mut c| {
                c.size = (c.size - lw).max(0.0);
                c
            });
            let ring = vec![
                rect_shape(o, w, h, corners),
                rect_shape(o, w - 2.0 * lw, h - 2.0 * lw, inner).hole(),
            ];
            cut_thermal(ring, angle, spokes, gap, w.max(h))
        }
        "o_ths" | "oblong_ths" => {
            let (w, h) = (v(0)?, v(1)?);
            let lw = v(5)?;
            let ring = if n.prefix == "oblong_ths" && n.style == Some('s') {
                vec![
                    rect_shape(o, w, h, None),
                    rect_shape(o, w - 2.0 * lw, h - 2.0 * lw, None).hole(),
                ]
            } else {
                vec![
                    stadium(o, w, h),
                    stadium(o, w - 2.0 * lw, h - 2.0 * lw).hole(),
                ]
            };
            cut_thermal(
                ring,
                raw(2).unwrap_or(0.0),
                spokes(raw(3)),
                v(4).unwrap_or(0.0),
                w.max(h),
            )
        }
        "moire" => {
            let (rw, rg) = (v(0)?, v(1)?);
            let nr = raw(2).unwrap_or(1.0) as usize;
            let (lw, ll) = (v(3).unwrap_or(0.0), v(4).unwrap_or(0.0));
            let la = raw(5).unwrap_or(0.0);
            let mut out: Shape = Vec::new();
            for k in 0..nr.min(200) {
                let ro = (k as f64 + 1.0) * (rw + rg);
                out.push(Contour::circle(o, ro));
                out.push(Contour::circle(o, (ro - rw).max(0.0)).hole());
            }
            for a in [la, la + 90.0] {
                let (s, c) = a.to_radians().sin_cos();
                let (dx, dy) = (c * ll / 2.0, s * ll / 2.0);
                let (nx, ny) = (-s * lw / 2.0, c * lw / 2.0);
                let line = closed(&[
                    p(-dx + nx, -dy + ny),
                    p(dx + nx, dy + ny),
                    p(dx - nx, dy - ny),
                    p(-dx - nx, -dy - ny),
                ]);
                out = union(&out, &vec![line]);
            }
            out
        }
        "null" => Vec::new(),
        "hplate" => {
            let (w, h, c) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?);
            vec![closed(&[
                p(-w, -h),
                p(w - c, -h),
                p(w, 0.0),
                p(w - c, h),
                p(-w, h),
            ])]
        }
        "rhplate" => {
            let (w, h, c) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?);
            vec![closed(&[
                p(-w, -h),
                p(w, -h),
                p(w - c, 0.0),
                p(w, h),
                p(-w, h),
            ])]
        }
        "fhplate" => {
            let (w, h, vc, hc) = (v(0)? / 2.0, v(1)? / 2.0, v(2)?, v(3)?);
            vec![closed(&[
                p(-w, -h),
                p(w - hc, -h),
                p(w, -h + vc),
                p(w, h - vc),
                p(w - hc, h),
                p(-w, h),
            ])]
        }
        "radhplate" => {
            let (w, h, ms) = (v(0)?, v(1)?, v(2)?);
            difference(
                &vec![rect_shape(o, w, h, None)],
                &vec![Contour::circle(p(w / 2.0, 0.0), ms / 2.0)],
            )
        }
        "dshape" => {
            let (w, h, r) = (v(0)?, v(1)?, v(2)?);
            let x = w / 2.0 - r;
            let hh = h / 2.0;
            // Arc through (x, -hh), (w/2, 0), (x, hh).
            let center = if r > 1e-12 {
                p(x + (r * r - hh * hh) / (2.0 * r), 0.0)
            } else {
                p(x, 0.0)
            };
            let mut segs = vec![Seg::Line(p(x, -hh))];
            if r > 1e-12 {
                segs.push(Seg::Arc {
                    to: p(x, hh),
                    center,
                    cw: false,
                });
            } else {
                segs.push(Seg::Line(p(x, hh)));
            }
            segs.push(Seg::Line(p(-w / 2.0, hh)));
            segs.push(Seg::Line(p(-w / 2.0, -hh)));
            vec![Contour {
                island: true,
                start: p(-w / 2.0, -hh),
                segs,
            }]
        }
        "cross" => {
            // cross<w>x<h>x<hs>x<vs>x<hc>x<vc>x[r|s]: a horizontal bar of
            // height hs at vc percent and a vertical bar of width vs at hc
            // percent of the box; inside corner radii are not drawn.
            let (w, h, hs, vs) = (v(0)?, v(1)?, v(2)?, v(3)?);
            let (hc, vc) = (raw(4).unwrap_or(50.0), raw(5).unwrap_or(50.0));
            let x = -w / 2.0 + w * hc / 100.0;
            let y = -h / 2.0 + h * vc / 100.0;
            let round = n.style == Some('r');
            let hb = if round {
                stadium(p(0.0, y), w, hs)
            } else {
                rect_shape(p(0.0, y), w, hs, None)
            };
            let vb = if round {
                stadium(p(x, 0.0), vs, h)
            } else {
                rect_shape(p(x, 0.0), vs, h, None)
            };
            union(&vec![hb], &vec![vb])
        }
        "dogbone" => {
            // Drawn as two horizontal bars and a vertical bar (the
            // standard's variations are not all reproduced).
            let (w, h, hs, vs) = (v(0)?, v(1)?, v(2)?, v(3)?);
            let hc = raw(4).unwrap_or(50.0);
            let x = -w / 2.0 + w * hc / 100.0;
            let top = rect_shape(p(0.0, h / 2.0 - hs / 2.0), w, hs, None);
            let bot = rect_shape(p(0.0, -h / 2.0 + hs / 2.0), w, hs, None);
            let mid = rect_shape(p(x, 0.0), vs, h, None);
            union(&union(&vec![top], &vec![bot]), &vec![mid])
        }
        "dpack" => {
            let (w, h, hg, vg) = (v(0)?, v(1)?, v(2)?, v(3)?);
            let (hn, vn) = (raw(4)?.max(1.0) as usize, raw(5)?.max(1.0) as usize);
            let ra = v(6).unwrap_or(0.0);
            let hs = (w - hg * (hn as f64 - 1.0)) / hn as f64;
            let vs = (h - vg * (vn as f64 - 1.0)) / vn as f64;
            if hs <= 0.0 || vs <= 0.0 {
                return None;
            }
            let k = (ra > 0.0).then_some(Corners {
                chamfer: false,
                size: ra,
                which: [true; 4],
            });
            let mut out = Vec::new();
            for i in 0..hn.min(100) {
                for j in 0..vn.min(100) {
                    let c = p(
                        -w / 2.0 + hs / 2.0 + i as f64 * (hs + hg),
                        h / 2.0 - vs / 2.0 - j as f64 * (vs + vg),
                    );
                    out.push(rect_shape(c, hs, vs, k));
                }
            }
            out
        }
        _ => return None,
    };
    Some(s)
}

/// Whether lines drawn with this symbol get round ends (`r`), square
/// ends (`s`), or neither.
pub fn line_end(name: &str) -> Option<bool> {
    let n = parse_name(name)?;
    match n.prefix {
        "r" => Some(true),
        "s" => Some(false),
        _ => None,
    }
}

/// Width of lines and arcs drawn with a round or square symbol, mm.
pub fn line_width(name: &str, units: Units) -> Option<f64> {
    let n = parse_name(name)?;
    match n.prefix {
        "r" | "s" => n.nums.first().map(|v| units.size_mm(*v)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{area, bbox, contains};
    use std::f64::consts::PI;

    const U: Units = Units::Mm; // sizes in microns
    fn sh(name: &str) -> Shape {
        shape(name, U).unwrap_or_else(|| panic!("{name}"))
    }
    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }
    fn bb(name: &str) -> (f64, f64, f64, f64) {
        let b = bbox(&sh(name)).unwrap();
        (b.min.x, b.min.y, b.max.x, b.max.y)
    }
    fn at(name: &str, x: f64, y: f64) -> bool {
        contains(&sh(name), Point::new(x, y))
    }

    #[test]
    fn names_parse() {
        let n = parse_name("rect60x30xr5x13").unwrap();
        assert_eq!(n.prefix, "rect");
        assert_eq!(n.nums, vec![60.0, 30.0]);
        let c = n.corners.unwrap();
        assert!(!c.chamfer && c.which == [true, false, true, false]);
        assert_eq!(
            parse_name("s_ths200x180x15x5x10xr20").unwrap().prefix,
            "s_ths"
        );
        assert_eq!(parse_name("s40").unwrap().prefix, "s");
        assert_eq!(parse_name("sr_ths60x40x45x4x10").unwrap().prefix, "sr_ths");
        assert_eq!(
            parse_name("oblong_ths1200x800x45x4x50x100xr")
                .unwrap()
                .style,
            Some('r')
        );
        assert_eq!(parse_name("hole50xpx4x5").unwrap().nums, vec![50.0]);
        assert!(parse_name("my_symbol").is_none());
        assert!(parse_name("square_pad").is_none());
        assert_eq!(parse_name("r12.5").unwrap().nums, vec![12.5]);
    }

    #[test]
    fn units_mils_and_microns() {
        // r10 in an imperial file is 10 mil = 0.254 mm; in metric 10 um.
        let b = bbox(&shape("r10", Units::Inch).unwrap()).unwrap();
        assert!(near(b.width(), 0.254, 1e-6));
        let b = bbox(&shape("r10", Units::Mm).unwrap()).unwrap();
        assert!(near(b.width(), 0.010, 1e-6));
    }

    #[test]
    fn round_square_rect_oval_diamond() {
        let a = area(&sh("r1000"));
        assert!(near(a, PI * 0.25, 1e-5), "{a}");
        assert_eq!(bb("s400"), (-0.2, -0.2, 0.2, 0.2));
        assert!(near(area(&sh("rect600x300")), 0.18, 1e-9));
        // Oval 600 x 300: rectangle 300 x 300 plus a disc of radius 150.
        let a = area(&sh("oval600x300"));
        assert!(near(a, 0.3 * 0.3 + PI * 0.15 * 0.15, 1e-5), "{a}");
        assert!(at("oval600x300", 0.29, 0.0) && !at("oval600x300", 0.29, 0.14));
        assert!(near(area(&sh("di600x300")), 0.09, 1e-9));
        assert!(at("di600x300", 0.0, 0.14) && !at("di600x300", 0.2, 0.1));
    }

    #[test]
    fn rounded_and_chamfered_corners() {
        // rect600x300xr50: area loses (4 - pi) r^2 per corner.
        let r: f64 = 0.05;
        let a = area(&sh("rect600x300xr50"));
        assert!(near(a, 0.18 - 4.0 * (4.0 - PI) / 4.0 * r * r, 1e-5), "{a}");
        // Corners 1 and 3 only: top right and bottom left are cut.
        assert!(!at("rect600x300xr50x13", 0.299, 0.149));
        assert!(at("rect600x300xr50x13", -0.299, 0.149));
        assert!(!at("rect600x300xr50x13", -0.299, -0.149));
        assert!(at("rect600x300xr50x13", 0.299, -0.149));
        // Chamfer 80 on corners 1 and 2 (the specification's example
        // rect100x50xc8x12 scaled): the top corners are cut.
        let c = "rect1000x500xc80x12";
        assert!(!at(c, 0.49, 0.24) && !at(c, -0.49, 0.24));
        assert!(at(c, 0.49, -0.24) && at(c, -0.49, -0.24));
        let a = area(&sh(c));
        assert!(near(a, 0.5 - 2.0 * 0.08 * 0.08 / 2.0, 1e-9), "{a}");
    }

    #[test]
    fn octagon_hexagons_triangle_half_oval() {
        let a = area(&sh("oct600x600x200"));
        assert!(near(a, 0.36 - 4.0 * 0.02, 1e-9), "{a}");
        // hex_l: points left and right.
        assert!(at("hex_l600x400x100", 0.29, 0.0) && !at("hex_l600x400x100", 0.29, 0.19));
        assert!(at("hex_l600x400x100", 0.0, 0.19));
        // hex_s: points top and bottom.
        assert!(at("hex_s400x600x100", 0.0, 0.29) && !at("hex_s400x600x100", 0.19, 0.29));
        // Triangle: apex up.
        assert!(at("tri300x600", 0.0, 0.28) && !at("tri300x600", 0.1, 0.28));
        assert!(at("tri300x600", 0.14, -0.29));
        // Half oval: flat left, round right.
        assert!(at("oval_h600x300", -0.299, 0.149) && !at("oval_h600x300", 0.299, 0.149));
        assert_eq!(bb("oval_h600x300").0, -0.3);
    }

    #[test]
    fn donuts() {
        let a = area(&sh("donut_r600x300"));
        assert!(near(a, PI * (0.09 - 0.0225), 1e-5), "{a}");
        assert!(!at("donut_r600x300", 0.0, 0.0) && at("donut_r600x300", 0.2, 0.0));
        assert!(near(area(&sh("donut_s600x300")), 0.36 - 0.09, 1e-9));
        let a = area(&sh("donut_sr600x300"));
        assert!(near(a, 0.36 - PI * 0.0225, 1e-5));
        assert!(near(
            area(&sh("donut_rc600x400x50")),
            0.24 - 0.5 * 0.3,
            1e-9
        ));
        // Oval donut: outer 600 x 300, line 50.
        let a = area(&sh("donut_o600x300x50"));
        let o = 0.3 * 0.3 + PI * 0.15 * 0.15;
        let i = 0.3 * 0.2 + PI * 0.1 * 0.1;
        assert!(near(a, o - i, 1e-5), "{a}");
        // Rounded square donut.
        assert!(!at("donut_s600x400xr100", 0.299, 0.299));
        assert!(at("donut_s600x400xr100", 0.25, 0.0));
    }

    #[test]
    fn butterflies() {
        assert!(at("bfr600", -0.1, 0.1) && at("bfr600", 0.1, -0.1));
        assert!(!at("bfr600", 0.1, 0.1) && !at("bfr600", -0.1, -0.1));
        assert!(near(area(&sh("bfr600")), PI * 0.09 / 2.0, 1e-5));
        assert!(at("bfs600", -0.2, 0.2) && !at("bfs600", 0.2, 0.2));
        assert!(near(area(&sh("bfs600")), 0.09 * 2.0, 1e-9));
    }

    #[test]
    fn round_thermals() {
        // thr: 4 spokes at 45: gaps at 45, 135, ...; copper at 0 deg.
        let t = "thr600x400x45x4x100";
        assert!(at(t, 0.25, 0.0));
        assert!(!at(
            t,
            0.25 * std::f64::consts::FRAC_1_SQRT_2,
            0.25 * std::f64::consts::FRAC_1_SQRT_2
        ));
        assert!(!at(t, 0.0, 0.0));
        // ths with gaps at 0: no copper on the axes.
        let s = "ths600x400x0x4x100";
        assert!(!at(s, 0.25, 0.0) && !at(s, 0.0, 0.25));
        assert!(at(
            s,
            0.25 * std::f64::consts::FRAC_1_SQRT_2,
            0.25 * std::f64::consts::FRAC_1_SQRT_2
        ));
        // ths area: annulus minus four straight gaps of width 0.1 between
        // radius 0.2 and 0.3 (about 4 * 0.1 * 0.1).
        let a = area(&sh(s));
        let ann = PI * (0.09 - 0.04);
        assert!(near(a, ann - 4.0 * 0.1 * 0.1, 2e-3), "{a}");
        // Rounded ends are inside the squared ones.
        assert!(area(&sh("thr600x400x0x4x100")) < a);
    }

    #[test]
    fn square_and_rect_thermals() {
        let t = "s_ths600x400x45x4x60";
        assert!(at(t, 0.25, 0.0) && !at(t, 0.0, 0.0));
        assert!(!at(t, 0.25, 0.25)); // gap on the diagonal
        let t = "rc_ths800x400x0x4x60x50";
        assert!(!at(t, 0.38, 0.0)); // gap on the x axis
        assert!(at(t, 0.38, 0.15) && !at(t, 0.3, 0.1));
        let t = "sr_ths600x400x45x4x60";
        assert!(at(t, 0.27, 0.0) && at(t, 0.28, 0.28 * 0.0) && !at(t, 0.0, 0.0));
        let t = "o_ths800x400x0x4x60x50";
        assert!(!at(t, 0.38, 0.0) && at(t, 0.25, 0.18));
        let t = "s_tho600x400x45x4x60";
        assert!(!at(t, 0.29, 0.29) && at(t, 0.0, 0.25));
        let t = "s_thr600x400x45x4x60";
        assert!(at(t, 0.0, 0.25) && !at(t, 0.29, 0.29));
    }

    #[test]
    fn other_symbols() {
        assert!(near(area(&sh("el600x300")), PI * 0.3 * 0.15, 2e-4));
        assert!(sh("null").is_empty());
        let m = sh("moire50x100x2x20x800x0");
        assert!(at("moire50x100x2x20x800x0", 0.13, 0.05));
        assert!(!m.is_empty());
        assert!(near(
            area(&sh("hplate2000x1000x500")),
            2.0 * 1.0 - 0.5 * 0.5,
            1e-9
        ));
        assert!(at("hplate2000x1000x500", 0.99, 0.0) && !at("hplate2000x1000x500", 0.99, 0.4));
        assert!(!at("rhplate2000x1000x500", 0.9, 0.0) && at("rhplate2000x1000x500", 0.97, 0.49));
        assert!(
            at("fhplate2000x1000x300x400", 0.99, 0.0)
                && !at("fhplate2000x1000x300x400", 0.99, 0.45)
        );
        assert!(
            !at("radhplate2000x1000x400", 0.95, 0.0) && at("radhplate2000x1000x400", 0.95, 0.4)
        );
        assert!(at("dshape2000x1000x500", 0.95, 0.0) && !at("dshape2000x1000x500", 0.95, 0.45));
        let d = sh("dpack1000x1000x100x100x3x3");
        assert_eq!(d.len(), 9);
        assert!(
            !at("dpack1000x1000x100x100x3x3", -0.32, 0.0)
                == !at("dpack1000x1000x100x100x3x3", -0.32, 0.0)
        );
        assert!(
            at("cross1000x1000x200x200x50x50xs", 0.45, 0.0)
                && !at("cross1000x1000x200x200x50x50xs", 0.45, 0.45)
        );
        assert!(shape("bogus10", U).is_none());
    }

    #[test]
    fn all_prefixes_have_shapes() {
        for (name, ok) in [
            ("r10", true),
            ("s10", true),
            ("rect10x20", true),
            ("oval10x20", true),
            ("di10x20", true),
            ("oct30x30x5", true),
            ("donut_r20x10", true),
            ("donut_s20x10", true),
            ("donut_sr20x10", true),
            ("donut_rc30x20x2", true),
            ("donut_o30x20x2", true),
            ("hex_l30x20x5", true),
            ("hex_s20x30x5", true),
            ("bfr20", true),
            ("bfs20", true),
            ("tri20x30", true),
            ("oval_h30x20", true),
            ("thr60x40x45x4x10", true),
            ("ths60x40x45x4x10", true),
            ("s_ths60x40x45x4x10", true),
            ("s_tho60x40x45x4x10", true),
            ("s_thr60x40x45x4x10", true),
            ("sr_ths60x40x45x4x10", true),
            ("rc_ths60x40x45x4x10x5", true),
            ("rc_tho60x40x45x4x10x5", true),
            ("o_ths60x30x0x4x5x5", true),
            ("oblong_ths60x30x0x4x5x5xs", true),
            ("el60x30", true),
            ("moire5x10x4x4x100x0", true),
            ("hole50xpx4x5", true),
            ("null7", true),
            ("hplate20x10x5", true),
            ("rhplate20x10x5", true),
            ("fhplate20x10x3x4", true),
            ("radhplate20x10x4", true),
            ("dshape20x10x5", true),
            ("cross30x30x10x10x50x50xr", true),
            ("dogbone50x50x10x15x50xsxr3", true),
            ("dpack100x100x15x15x3x3", true),
        ] {
            assert_eq!(shape(name, Units::Inch).is_some(), ok, "{name}");
        }
    }
}

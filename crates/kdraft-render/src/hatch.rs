//! Hatching of cut faces (section views): parallel lines clipped to
//! closed outlines (even-odd, so loops inside loops are holes), and the
//! hatch pattern of the n-th part so that neighbouring parts differ.

use kdraft_board::geom::Point;

/// Angle (degrees, counter-clockwise on paper) and spacing factor of the
/// hatch of the part with index `i`: 45 and 135 degrees alternate, the
/// spacing changes every second part.
pub fn pattern(i: usize) -> (f64, f64) {
    let angle = if i.is_multiple_of(2) { 45.0 } else { 135.0 };
    let factor = [1.0, 0.6, 1.5][(i / 2) % 3];
    (angle, factor)
}

/// Hatch lines at `angle_deg` (counter-clockwise on paper; sheet y points
/// down) and `spacing` mm inside the loops (sheet mm), as segments.
pub fn hatch(loops: &[Vec<Point>], angle_deg: f64, spacing: f64) -> Vec<(Point, Point)> {
    if spacing <= 0.0 || loops.iter().all(|l| l.len() < 3) {
        return Vec::new();
    }
    // Into a frame where the hatch lines are horizontal: rotate by the
    // angle (y down: counter-clockwise on paper is a negative rotation).
    let a = angle_deg.to_radians();
    let (s, c) = a.sin_cos();
    let to = |p: Point| Point::new(p.x * c - p.y * s, p.x * s + p.y * c);
    let back = |p: Point| Point::new(p.x * c + p.y * s, -p.x * s + p.y * c);
    let rl: Vec<Vec<Point>> = loops
        .iter()
        .map(|l| l.iter().map(|p| to(*p)).collect())
        .collect();
    let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for l in &rl {
        for p in l {
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
    }
    let mut out = Vec::new();
    let start = (y0 / spacing).floor() * spacing + spacing / 2.0;
    let mut y = start;
    let mut guard = 0;
    while y < y1 && guard < 100_000 {
        guard += 1;
        let mut xs = Vec::new();
        for l in &rl {
            let n = l.len();
            for i in 0..n {
                let (p, q) = (l[i], l[(i + 1) % n]);
                if (p.y <= y) != (q.y <= y) {
                    xs.push(p.x + (y - p.y) / (q.y - p.y) * (q.x - p.x));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.chunks_exact(2) {
            if pair[1] - pair[0] > 1e-9 {
                out.push((back(Point::new(pair[0], y)), back(Point::new(pair[1], y))));
            }
        }
        y += spacing;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, s: f64) -> Vec<Point> {
        vec![
            Point::new(x0, y0),
            Point::new(x0 + s, y0),
            Point::new(x0 + s, y0 + s),
            Point::new(x0, y0 + s),
        ]
    }

    #[test]
    fn hatch_fills_a_square_and_leaves_its_hole() {
        // 10 x 10 square, horizontal lines every mm: ten lines of 10 mm.
        let h = hatch(&[square(0.0, 0.0, 10.0)], 0.0, 1.0);
        assert_eq!(h.len(), 10);
        assert!(h.iter().all(|(a, b)| (a.dist(*b) - 10.0).abs() < 1e-9));
        // A 4 x 4 hole in the middle: lines through it are split.
        let h = hatch(&[square(0.0, 0.0, 10.0), square(3.0, 3.0, 4.0)], 0.0, 1.0);
        let total: f64 = h.iter().map(|(a, b)| a.dist(*b)).sum();
        assert!((total - (100.0 - 16.0)).abs() < 1e-9, "{total}");
        // At 45 degrees the covered area is the same (line length times
        // spacing), within one line.
        let h = hatch(&[square(0.0, 0.0, 10.0)], 45.0, 0.5);
        let total: f64 = h.iter().map(|(a, b)| a.dist(*b)).sum();
        assert!((total * 0.5 - 100.0).abs() < 8.0, "{total}");
        // 45 degrees counter-clockwise on paper (y down): the segments run
        // up to the right, so dy has the opposite sign of dx.
        let (a, b) = h[h.len() / 2];
        assert!((b.x - a.x) * (b.y - a.y) < 0.0);
    }

    #[test]
    fn patterns_of_neighbours_differ() {
        for i in 0..10 {
            assert_ne!(pattern(i), pattern(i + 1));
        }
        assert_eq!(pattern(0), (45.0, 1.0));
    }
}

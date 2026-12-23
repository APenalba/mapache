//! Cutting and thinning of lines and rings, shared by the pack builder and the tile decoder.

pub type Point = [i32; 2];

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub fn grown(self, by: i32) -> Self {
        Self {
            min: self.min.map(|v| v.saturating_sub(by)),
            max: self.max.map(|v| v.saturating_add(by)),
        }
    }
}

/// Where the line through `p` and `q` meets a border. It depends on nothing but the segment and
/// the border, so the cells on both sides of it compute the same point.
fn crossing(p: Point, q: Point, axis: usize, border: i32) -> Point {
    let other = 1 - axis;
    let run = i64::from(q[axis]) - i64::from(p[axis]);
    let rise = i64::from(q[other]) - i64::from(p[other]);
    let part = i64::from(border) - i64::from(p[axis]);
    let mut point = p;
    point[axis] = border;
    if run != 0 {
        let rounded = (rise as f64 * part as f64 / run as f64).round() as i64;
        point[other] = (i64::from(p[other]) + rounded) as i32;
    }
    point
}

fn clip_segment(p: Point, q: Point, rect: &Rect) -> Option<(Point, Point)> {
    let (mut a, mut b) = (p, q);
    for axis in 0..2 {
        for (border, below) in [(rect.min[axis], true), (rect.max[axis], false)] {
            let outside = |v: Point| {
                if below {
                    v[axis] < border
                } else {
                    v[axis] > border
                }
            };
            match (outside(a), outside(b)) {
                (true, true) => return None,
                (true, false) => a = crossing(p, q, axis, border),
                (false, true) => b = crossing(p, q, axis, border),
                (false, false) => {}
            }
        }
    }
    let inside = |v: Point| [0, 1].map(|i| v[i].max(rect.min[i]).min(rect.max[i]));
    Some((inside(a), inside(b)))
}

/// The parts of a line inside `rect`, borders included.
pub fn clip_line(line: &[Point], rect: &Rect) -> Vec<Vec<Point>> {
    let mut pieces: Vec<Vec<Point>> = Vec::new();
    for pair in line.windows(2) {
        let Some((a, b)) = clip_segment(pair[0], pair[1], rect) else {
            continue;
        };
        if a == b {
            continue;
        }
        match pieces.last_mut() {
            Some(piece) if piece.last() == Some(&a) => piece.push(b),
            _ => pieces.push(vec![a, b]),
        }
    }
    pieces
}

/// The part of a filled ring inside `rect`, empty when there is none. The ring closes by itself:
/// its first point is not repeated.
pub fn clip_ring(ring: &[Point], rect: &Rect) -> Vec<Point> {
    let mut ring = ring.to_vec();
    for axis in 0..2 {
        for (border, below) in [(rect.min[axis], true), (rect.max[axis], false)] {
            let outside = |v: Point| {
                if below {
                    v[axis] < border
                } else {
                    v[axis] > border
                }
            };
            let Some(&last) = ring.last() else {
                return ring;
            };
            let mut previous = last;
            let mut kept = Vec::with_capacity(ring.len());
            for &point in &ring {
                if outside(previous) != outside(point) {
                    kept.push(crossing(previous, point, axis, border));
                }
                if !outside(point) {
                    kept.push(point);
                }
                previous = point;
            }
            kept.dedup();
            ring = kept;
        }
    }
    if ring.len() < 3 { Vec::new() } else { ring }
}

/// Drops the points of a line that lie within `tolerance` of what remains (Douglas-Peucker).
/// Both ends stay, and so does every point `fixed` names.
pub fn simplify(line: &[Point], tolerance: f64, fixed: impl Fn(usize) -> bool) -> Vec<Point> {
    let kept = outline(line, tolerance, fixed).into_iter();
    let mut kept: Vec<Point> = kept.map(|i| line[i]).collect();
    kept.dedup();
    kept
}

/// Which points [`simplify`] keeps.
pub fn outline(line: &[Point], tolerance: f64, fixed: impl Fn(usize) -> bool) -> Vec<usize> {
    let Some(end) = line.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut keep: Vec<bool> = (0..=end).map(|i| i == 0 || i == end || fixed(i)).collect();
    let anchors: Vec<usize> = (0..=end).filter(|&i| keep[i]).collect();
    let mut spans: Vec<(usize, usize)> = anchors.windows(2).map(|w| (w[0], w[1])).collect();
    while let Some((from, to)) = spans.pop() {
        let farthest = (from + 1..to)
            .map(|i| (i, distance_to_segment(line[i], line[from], line[to])))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, distance)) = farthest
            && distance > tolerance
        {
            keep[at] = true;
            spans.extend([(from, at), (at, to)]);
        }
    }
    (0..=end).filter(|&i| keep[i]).collect()
}

/// [`simplify`] for a ring whose first point is not repeated. Empty if nothing is left of it.
pub fn simplify_ring(ring: &[Point], tolerance: f64) -> Vec<Point> {
    let Some(&first) = ring.first() else {
        return Vec::new();
    };
    let far = (0..ring.len())
        .max_by_key(|&i| {
            let [x, y] = [0, 1].map(|k| i64::from(ring[i][k]) - i64::from(first[k]));
            x.saturating_mul(x).saturating_add(y.saturating_mul(y))
        })
        .unwrap_or(0);
    let mut closed = ring.to_vec();
    closed.push(first);
    let mut thin = simplify(&closed, tolerance, |i| i == far);
    thin.pop();
    if thin.len() < 3 { Vec::new() } else { thin }
}

/// Twice the signed area.
pub fn doubled_area(ring: &[Point]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter()
        .zip(next)
        .map(|(a, b)| f64::from(a[0]) * f64::from(b[1]) - f64::from(b[0]) * f64::from(a[1]))
        .sum()
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let from_a = |v: Point| [0, 1].map(|i| f64::from(v[i]) - f64::from(a[i]));
    let ([px, py], [bx, by]) = (from_a(p), from_a(b));
    let along = nearest_on_segment([px, py], [bx, by]);
    (px - along * bx).hypot(py - along * by)
}

/// How far along the segment from the origin to `end` its closest point to `p` is, 0 to 1.
fn nearest_on_segment(p: [f64; 2], end: [f64; 2]) -> f64 {
    let length = end[0] * end[0] + end[1] * end[1];
    if length == 0.0 {
        return 0.0;
    }
    ((p[0] * end[0] + p[1] * end[1]) / length).clamp(0.0, 1.0)
}

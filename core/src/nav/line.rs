//! Geometry along a polyline.

use crate::geo::{World, bearing_difference};
use crate::route::Route;

/// A line on the ground measured from its start. It has two points or more, none repeated.
#[derive(Debug)]
pub struct Line {
    points: Vec<World>,
    along_m: Vec<f64>,
}

/// What is known when looking for a place on a line.
pub(super) struct Query {
    pub position: World,
    pub sigma_m: f64,
    /// Bearing of the movement and how far it may be off.
    pub course: Option<(f64, f64)>,
    /// Where on the line the place should be, and how far that may be off.
    pub expected: (f64, f64),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Match {
    pub along_m: f64,
    /// Distance from the line.
    pub aside_m: f64,
    /// Angle between the course and the line. Zero without a course.
    pub turned_deg: f64,
    /// Squared deviations from what was known, added up. About 2 is ordinary.
    pub cost: f64,
}

struct Projection {
    /// Not limited to the segment.
    along_m: f64,
    aside_m: f64,
    bearing: f64,
}

impl Line {
    pub fn new(points: &[World]) -> Option<Self> {
        Self::build(points, |last, along, _, point| {
            along + last.distance_to(point)
        })
    }

    pub fn from_route(route: &Route) -> Option<Self> {
        if route.along_m.len() != route.points.len() {
            return Self::new(&route.points);
        }
        Self::build(&route.points, |_, _, index, _| {
            f64::from(route.along_m[index])
        })
    }

    fn build(points: &[World], measure: impl Fn(World, f64, usize, World) -> f64) -> Option<Self> {
        let mut line = Self {
            points: vec![*points.first()?],
            along_m: vec![0.0],
        };
        for (index, &point) in points.iter().enumerate().skip(1) {
            let (last, along) = line.end();
            let next = measure(last, along, index, point);
            if point != last && next > along && next.is_finite() {
                line.points.push(point);
                line.along_m.push(next);
            }
        }
        (line.points.len() > 1).then_some(line)
    }

    fn end(&self) -> (World, f64) {
        let last = self.points.len() - 1;
        (self.points[last], self.along_m[last])
    }

    pub fn length_m(&self) -> f64 {
        self.end().1
    }

    /// Index of the segment that holds `along_m`, limited to the line.
    fn segment_at(&self, along_m: f64) -> usize {
        self.along_m
            .partition_point(|&start| start <= along_m)
            .clamp(1, self.points.len() - 1)
            - 1
    }

    /// The point `along_m` metres from the start, limited to the line.
    pub fn at(&self, along_m: f64) -> World {
        let i = self.segment_at(along_m);
        let (start, end) = (self.along_m[i], self.along_m[i + 1]);
        let share = ((along_m - start) / (end - start)).clamp(0.0, 1.0);
        let (east, south) = self.points[i + 1].offset_from(self.points[i]);
        self.points[i].moved_by(east * share, south * share)
    }

    /// Bearing of the line, rounding its corners as a bike does.
    pub fn bearing_at(&self, along_m: f64) -> f64 {
        const REACH_M: f64 = 6.0;
        let along_m = along_m.clamp(0.0, self.length_m());
        let (behind, ahead) = (self.at(along_m - REACH_M), self.at(along_m + REACH_M));
        // Where a line folds back on itself both ends meet and say nothing.
        if behind.distance_to(ahead) > 1.0 {
            behind.bearing_to(ahead)
        } else {
            let i = self.segment_at(along_m);
            self.points[i].bearing_to(self.points[i + 1])
        }
    }

    fn project(&self, segment: usize, position: World) -> Projection {
        let (a, b) = (self.points[segment], self.points[segment + 1]);
        let (east, south) = b.offset_from(a);
        let (x, y) = position.offset_from(a);
        let length = east.hypot(south);
        Projection {
            along_m: self.along_m[segment] + (x * east + y * south) / length,
            aside_m: ((x * south - y * east) / length).abs(),
            bearing: east.atan2(-south).to_degrees().rem_euclid(360.0),
        }
    }

    /// The place between `from_m` and `to_m` that agrees best with everything known.
    pub(super) fn find(&self, from_m: f64, to_m: f64, query: &Query) -> Option<Match> {
        let (expected, spread) = query.expected;
        let near = query.sigma_m.powi(-2);
        let prior = spread.powi(-2);
        (self.segment_at(from_m)..=self.segment_at(to_m))
            .map(|i| {
                let foot = self.project(i, query.position);
                let along_m = ((foot.along_m * near + expected * prior) / (near + prior))
                    .clamp(self.along_m[i], self.along_m[i + 1]);
                let aside_m = foot.aside_m.hypot(along_m - foot.along_m);
                let (turned_deg, turned) = query.course.map_or((0.0, 0.0), |(course, sigma)| {
                    let turned = bearing_difference(course, foot.bearing);
                    (turned, turned / sigma)
                });
                Match {
                    along_m,
                    aside_m,
                    turned_deg,
                    cost: aside_m.powi(2) * near
                        + (along_m - expected).powi(2) * prior
                        + turned.powi(2),
                }
            })
            .min_by(|a, b| a.cost.total_cmp(&b.cost))
    }

    /// Every place where the line passes within `reach_m` of `position`, once per pass, as the
    /// distance along the line. With a heading, only where the line runs that way.
    pub(super) fn passes(&self, position: World, heading: Option<f64>, reach_m: f64) -> Vec<f64> {
        let mut found: Vec<(f64, f64)> = Vec::new();
        let scale = position.metres_per_unit();
        for i in 0..self.points.len() - 1 {
            let (start, end) = (self.along_m[i], self.along_m[i + 1]);
            // Most segments are far away, and this is much cheaper than the exact distance.
            let point = self.points[i];
            let units = point
                .x
                .abs_diff(position.x)
                .max(point.y.abs_diff(position.y));
            if f64::from(units) * scale > (reach_m + (end - start)) * 1.1 {
                continue;
            }
            let foot = self.project(i, position);
            let along = foot.along_m.clamp(start, end);
            let aside = foot.aside_m.hypot(along - foot.along_m);
            if aside > reach_m
                || heading.is_some_and(|h| bearing_difference(h, foot.bearing) > 60.0)
            {
                continue;
            }
            match found.last_mut() {
                Some(last) if along - last.0 < 4.0 * reach_m => {
                    if aside < last.1 {
                        *last = (along, aside);
                    }
                }
                _ => found.push((along, aside)),
            }
        }
        found.into_iter().map(|(along, _)| along).collect()
    }
}

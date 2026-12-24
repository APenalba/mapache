//! How the road bends at a manoeuvre, read from the route's own line.

use crate::geo::World;
use crate::route::{Route, Turn};

const STEP_M: f32 = 5.0;

/// The compass bearing of the route's first metres.
pub fn departure_bearing(route: &Route) -> Option<f32> {
    let line = Line::new(&route.points, &route.along_m);
    line.bearing(0.0, 30.0).map(|bearing| bearing as f32)
}

pub struct Line<'a> {
    points: &'a [World],
    along_m: &'a [f32],
}

impl<'a> Line<'a> {
    pub fn new(points: &'a [World], along_m: &'a [f32]) -> Self {
        Self { points, along_m }
    }

    /// Degrees from the road before `in_m` to the road after `out_m`, negative to the left.
    /// The metres closest to each are left out: junctions are drawn with kinks.
    pub fn bend(&self, in_m: f32, out_m: f32) -> Option<f32> {
        let before = self.bearing(in_m - 40.0, in_m - 10.0)?;
        let after = self.bearing(out_m + 10.0, out_m + 30.0)?;
        Some(signed(after - before) as f32)
    }

    /// A ramp onto a motorway: a real turn or just bearing off to one side.
    pub fn ramp(&self, at_m: f32, left: bool) -> Turn {
        let is_turn = self.bend(at_m, at_m).is_some_and(|bend| bend.abs() > 40.0);
        match (left, is_turn) {
            (true, true) => Turn::Left,
            (true, false) => Turn::SlightLeft,
            (false, true) => Turn::Right,
            (false, false) => Turn::SlightRight,
        }
    }

    /// Where a roundabout entered at `in_m` is left, looking no further than `end_m`.
    pub fn roundabout_exit(&self, in_m: f32, end_m: f32, clockwise: bool) -> Option<f32> {
        self.round(in_m, end_m, clockwise).map(|(exit_m, _)| exit_m)
    }

    /// The way traffic goes round, if the line stays in the circle long enough to tell.
    pub fn goes_clockwise(&self, in_m: f32, end_m: f32) -> Option<bool> {
        let (_, right) = self.round(in_m, end_m, true)?;
        let (_, left) = self.round(in_m, end_m, false)?;
        (right.max(left) > 60.0 && (right - left).abs() > 30.0).then_some(right > left)
    }

    /// The end of a roundabout and how many degrees it turns until there.
    ///
    /// Driving round turns steadily to one side and leaving turns back to the other, so the road out
    /// starts where the bearing has stopped advancing.
    fn round(&self, in_m: f32, end_m: f32, clockwise: bool) -> Option<(f32, f64)> {
        let side = if clockwise { 1.0 } else { -1.0 };
        let mut previous = self.bearing(in_m, in_m + STEP_M)?;
        let (mut turned, mut furthest, mut exit_m) = (0.0, 0.0, in_m);
        let mut here_m = in_m + STEP_M;
        while here_m < end_m && here_m - exit_m < 30.0 {
            let bearing = self.bearing(here_m, here_m + STEP_M)?;
            turned += signed(bearing - previous) * side;
            previous = bearing;
            if turned > furthest + 1.0 {
                (furthest, exit_m) = (turned, here_m);
            }
            here_m += STEP_M;
        }
        Some((exit_m, furthest))
    }

    fn bearing(&self, from_m: f32, to_m: f32) -> Option<f64> {
        let (from, to) = (self.at(from_m)?, self.at(to_m)?);
        (from != to).then(|| from.bearing_to(to))
    }

    /// The point this far along, held at the ends.
    fn at(&self, m: f32) -> Option<World> {
        let next = self.along_m.partition_point(|along| *along <= m);
        let Some(end_m) = self.along_m.get(next) else {
            return self.points.last().copied();
        };
        let Some(start) = next.checked_sub(1) else {
            return self.points.first().copied();
        };
        let (a, b) = (*self.points.get(start)?, *self.points.get(next)?);
        let start_m = self.along_m[start];
        let part = f64::from((m - start_m) / (end_m - start_m));
        let (east, south) = b.offset_from(a);
        Some(a.moved_by(east * part, south * part))
    }
}

fn signed(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

//! What lies ahead on a route: the next manoeuvres, and the distance and time left.

use crate::route::{Maneuver, Route, Traffic, Turn};

/// A manoeuvre stays the next one until the bike is through it.
const THROUGH_M: f64 = 6.0;

pub struct Plan {
    /// Only those that ask something of the rider.
    maneuvers: Vec<Maneuver>,
    /// Where each stretch of even pace starts, with the seconds left from there.
    pace: Vec<(f64, f64)>,
    length_m: f64,
}

#[derive(Clone, Debug)]
pub struct Step<'a> {
    pub index: usize,
    pub maneuver: &'a Maneuver,
    pub distance_m: f64,
}

#[derive(Clone, Debug)]
pub struct Outlook<'a> {
    pub remaining_m: f64,
    pub remaining_s: f64,
    pub next: Option<Step<'a>>,
    /// The manoeuvre after the next, when it follows so soon that the rider should know already.
    pub then: Option<Step<'a>>,
}

impl Plan {
    pub fn new(route: &Route) -> Self {
        let length_m = f64::from(route.length_m()).clamp(0.0, 1e8);
        let mut maneuvers: Vec<_> = route
            .maneuvers
            .iter()
            .filter(|m| !matches!(m.turn, Turn::Depart | Turn::Straight) && m.along_m.is_finite())
            .cloned()
            .collect();
        maneuvers.sort_by(|a, b| a.along_m.total_cmp(&b.along_m));
        Self {
            maneuvers,
            pace: pace(route, length_m),
            length_m,
        }
    }

    pub fn maneuvers(&self) -> &[Maneuver] {
        &self.maneuvers
    }

    pub fn outlook(&self, along_m: f64, speed_mps: f64) -> Outlook<'_> {
        let along_m = along_m.clamp(0.0, self.length_m);
        let index = self
            .maneuvers
            .partition_point(|m| f64::from(m.along_m) + THROUGH_M < along_m);
        let step = |index: usize| {
            let maneuver = self.maneuvers.get(index)?;
            Some(Step {
                index,
                maneuver,
                distance_m: (f64::from(maneuver.along_m) - along_m).max(0.0),
            })
        };
        let next = step(index);
        let then = step(index + 1).filter(|then| {
            let gap = then.distance_m - next.as_ref().map_or(0.0, |next| next.distance_m);
            gap < (speed_mps * 10.0).clamp(120.0, 300.0)
        });
        Outlook {
            remaining_m: self.length_m - along_m,
            remaining_s: self.seconds_left(along_m),
            next,
            then,
        }
    }

    fn seconds_left(&self, along_m: f64) -> f64 {
        let after = self.pace.partition_point(|&(from, _)| from <= along_m);
        match (after.checked_sub(1), self.pace.get(after)) {
            (Some(before), Some(&(to, left_there))) => {
                let (from, left) = self.pace[before];
                left_there + (left - left_there) * (to - along_m) / (to - from)
            }
            _ => 0.0,
        }
    }
}

/// Spreads the travel time over the route so that slow stretches get their larger share.
fn pace(route: &Route, length_m: f64) -> Vec<(f64, f64)> {
    let mut corners = vec![(0.0, 1.0)];
    for span in &route.traffic {
        let slowness = match span.level {
            Traffic::Slow => 2.0,
            Traffic::Jam => 5.0,
        };
        let start = corners.last().map_or(0.0, |&(from, _)| from);
        let (from, to) = (f64::from(span.from_m).max(start), f64::from(span.to_m));
        if to > from && to <= length_m + 1.0 {
            corners.push((from, slowness));
            corners.push((to.min(length_m), 1.0));
        }
    }
    corners.push((length_m, 1.0));

    let total: f64 = corners.windows(2).map(|w| (w[1].0 - w[0].0) * w[0].1).sum();
    let seconds_per_unit = f64::from(route.duration_s) / total.max(1.0);
    let mut left = f64::from(route.duration_s);
    let mut pace: Vec<(f64, f64)> = Vec::with_capacity(corners.len());
    for (i, &(from, _)) in corners.iter().enumerate() {
        if i > 0 {
            left -= (from - corners[i - 1].0) * corners[i - 1].1 * seconds_per_unit;
        }
        pace.push((from, left.max(0.0)));
    }
    pace
}

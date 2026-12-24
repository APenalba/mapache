//! What lies ahead on a route: the next manoeuvres, and the distance and time left.

use super::line::Line;
use crate::geo::{World, bearing_difference};
use crate::lang::is_latin;
use crate::route::{Maneuver, Route, Traffic, Turn};

/// A turn stays the next one until the bike is through it.
const THROUGH_M: f64 = 18.0;
const LONGEST_ROUNDABOUT_M: f64 = 150.0;
/// So far behind a turn the route is on the road that the turn led to.
const BEYOND_M: f64 = 10.0;

pub struct Plan {
    /// Only those that ask something of the rider.
    maneuvers: Vec<Maneuver>,
    /// Where each of them is over and the next one counts.
    ends_m: Vec<f64>,
    /// Those onto roads named in letters the rider may not know, each with a place on that road and
    /// the bearing of the route there.
    foreign: Vec<(usize, World, f64)>,
    /// Where each stretch of even pace starts, with the seconds left from there.
    pace: Vec<(f64, f64)>,
    length_m: f64,
}

#[derive(Clone, Debug)]
pub struct Step<'a> {
    pub index: usize,
    pub maneuver: &'a Maneuver,
    pub distance_m: f64,
    /// Metres along the route where it is over: for a roundabout, at the exit.
    pub end_m: f64,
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
        let line = Line::from_route(route);
        let ends_m = ends(&maneuvers, line.as_ref());
        let foreign = maneuvers.iter().zip(&ends_m).enumerate();
        let foreign = foreign.filter(|(_, (m, _))| !m.is_direction && !is_latin(&m.road));
        let foreign = foreign.filter_map(|(index, (_, end_m))| {
            let (line, beyond_m) = (line.as_ref()?, end_m + BEYOND_M);
            Some((index, line.at(beyond_m), line.bearing_at(beyond_m)))
        });
        Self {
            foreign: foreign.collect(),
            ends_m,
            maneuvers,
            pace: pace(route, length_m),
            length_m,
        }
    }

    pub fn maneuvers(&self) -> &[Maneuver] {
        &self.maneuvers
    }

    /// Asks for other names of the roads that the rider may not be able to read, once for each.
    /// `None` means later, and an empty name that there is none.
    pub fn rename(&mut self, mut name_at: impl FnMut(World, f64) -> Option<String>) {
        let maneuvers = &mut self.maneuvers;
        self.foreign.retain(|&(index, place, bearing)| {
            let name = name_at(place, bearing);
            if let Some(name) = name.as_ref().filter(|name| !name.is_empty()) {
                maneuvers[index].road.clone_from(name);
            }
            name.is_none()
        });
    }

    pub fn outlook(&self, along_m: f64, speed_mps: f64) -> Outlook<'_> {
        let along_m = along_m.clamp(0.0, self.length_m);
        let index = self.ends_m.partition_point(|end| *end < along_m);
        let step = |index: usize| {
            let maneuver = self.maneuvers.get(index)?;
            Some(Step {
                index,
                maneuver,
                distance_m: (f64::from(maneuver.along_m) - along_m).max(0.0),
                end_m: *self.ends_m.get(index)?,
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

fn ends(maneuvers: &[Maneuver], line: Option<&Line>) -> Vec<f64> {
    let starts = maneuvers.iter().map(|m| f64::from(m.along_m));
    let following = starts.clone().skip(1).chain([f64::INFINITY]);
    let ends = maneuvers.iter().zip(starts.zip(following));
    ends.map(|(maneuver, (start, following))| {
        // Close behind it, the next one has to be told in time.
        let through = (start + THROUGH_M).min((start + following) / 2.0);
        match (maneuver.turn, line) {
            (Turn::Roundabout { .. }, Some(line)) => {
                let longest = (start + LONGEST_ROUNDABOUT_M).min(following);
                roundabout_exit(line, start, longest).max(through)
            }
            _ => through,
        }
    })
    .collect()
}

/// Around the circle the line keeps bending to one side, and at the exit it stops. That side depends
/// on the country and the way out may bend to the other, so the one that lasts longer counts.
fn roundabout_exit(line: &Line, start_m: f64, end_m: f64) -> f64 {
    const STEP_M: f64 = 5.0;
    const BEND: f64 = 3.0;
    const LONGEST_STRAIGHT_M: f64 = 30.0;
    let exit = |to_right: bool| {
        let mut before = line.bearing_at(start_m - STEP_M);
        let (mut here_m, mut exit_m) = (start_m, start_m);
        while here_m < end_m && here_m - exit_m < LONGEST_STRAIGHT_M {
            let bearing = line.bearing_at(here_m);
            let is_right = (bearing - before).rem_euclid(360.0) < 180.0;
            if is_right == to_right && bearing_difference(bearing, before) > BEND {
                exit_m = here_m;
            }
            before = bearing;
            here_m += STEP_M;
        }
        exit_m
    };
    exit(true).max(exit(false))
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

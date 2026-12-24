//! Where on the route the bike is, and whether it is still on it.

use std::sync::Arc;

use super::line::{Line, Match, Query};
use crate::geo::{World, bearing_difference};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteState {
    /// Not yet on the route, as in a car park at the start.
    Joining,
    /// Riding away from where the route begins, which goes the other way.
    WrongWay,
    OnRoute,
    /// Probably left the route. A good moment to ask for another one, not yet to speak of it.
    Doubtful,
    OffRoute,
    Arrived,
}

/// A fix as the matching needs it.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    pub time_ms: u64,
    pub position: World,
    pub sigma_m: f64,
    /// `None` when standing or too slow for the course to mean anything.
    pub course: Option<f64>,
    pub speed: f64,
    /// Metres travelled since the fix before.
    pub moved_m: f64,
    /// The map shows the bike on a road that runs beside the route.
    pub is_beside: bool,
}

impl Seen {
    pub fn course_with_sigma(&self) -> Option<(f64, f64)> {
        self.course.map(|c| (c, 18.0 + 50.0 / self.speed.max(1.0)))
    }
}

/// Deviations up to this much are ordinary.
const ORDINARY_COST: f64 = 3.5;
/// Doubt that a single fix may add, so that one bad fix is never enough.
const WORST_FIX: f64 = 0.8;
/// Added by each fix on a road beside the route.
const BESIDE: f64 = 0.15;
const UNSEEN_DRIFT_M: f64 = 20.0;
const DOUBTFUL: f64 = 0.45;
const ARRIVED_M: f64 = 20.0;
/// Who leaves the route this close to the end is looking for a place to park.
const PARKING_M: f64 = 80.0;
const PARKING_MPS: f64 = 8.0;
/// Who stands this long this near has parked, whatever the last metres of the route say.
const PARKED_MS: u64 = 60_000;
const PARKED_M: f64 = 150.0;

pub(super) struct Progress {
    line: Arc<Line>,
    pub state: RouteState,
    pub along_m: f64,
    variance: f64,
    /// Off the route at 1.
    doubt: f64,
    /// Another part of the route that fits, and how many fixes in a row it has.
    elsewhere: Option<(f64, u32)>,
    /// Since when the bike stands near the end.
    parked_ms: Option<u64>,
    joining: Joining,
}

#[derive(Default)]
struct Joining {
    travelled_m: f64,
    nearest_m: Option<f64>,
    against_m: f64,
}

impl Progress {
    pub fn new(line: Arc<Line>) -> Self {
        Self {
            line,
            state: RouteState::Joining,
            along_m: 0.0,
            variance: 0.0,
            doubt: 0.0,
            elsewhere: None,
            parked_ms: None,
            joining: Joining::default(),
        }
    }

    pub fn change_line(&mut self, line: Arc<Line>, along_m: f64) {
        (self.line, self.along_m) = (line, along_m);
        self.elsewhere = None;
    }

    pub fn on_fix(&mut self, seen: &Seen) {
        match self.state {
            RouteState::Joining | RouteState::WrongWay => self.join(seen),
            RouteState::OnRoute | RouteState::Doubtful => self.keep_on(seen),
            RouteState::OffRoute => {
                self.along_m += seen.moved_m;
                self.look_elsewhere(seen, 2);
            }
            RouteState::Arrived => {}
        }
        if self.has_parked(seen) {
            self.state = RouteState::Arrived;
        }
    }

    fn has_parked(&mut self, seen: &Seen) -> bool {
        let end_m = self.line.length_m();
        let left = match self.state {
            RouteState::OffRoute => seen.position.distance_to(self.line.at(end_m)),
            _ => end_m - self.along_m,
        };
        if seen.speed > 0.0 || left > PARKED_M {
            self.parked_ms = None;
            return false;
        }
        let since_ms = *self.parked_ms.get_or_insert(seen.time_ms);
        seen.time_ms.saturating_sub(since_ms) >= PARKED_MS
    }

    fn join(&mut self, seen: &Seen) {
        let start = &mut self.joining;
        start.travelled_m += seen.moved_m;
        let travelled = start.travelled_m;
        // A round trip passes here again at its end, so the beginning is preferred.
        let query = |course, expected| Query {
            position: seen.position,
            sigma_m: seen.sigma_m,
            course,
            expected,
        };
        let whole = query(None, (travelled, 150.0 + travelled));
        let Some(rough) = self.line.find(0.0, self.line.length_m(), &whole) else {
            return;
        };
        // That preference pulls the place back, far from the start by more than a street.
        let expected = (rough.along_m, 150.0);
        let (from, to) = (rough.along_m - 300.0, rough.along_m + 300.0);
        let Some(nearest) = self.line.find(from, to, &query(None, expected)) else {
            return;
        };
        self.along_m = nearest.along_m;

        if seen.speed > 2.0
            && let Some(found) =
                self.line
                    .find(from, to, &query(seen.course_with_sigma(), expected))
            && found.aside_m < 1.5 * seen.sigma_m
            && found.turned_deg < 40.0
        {
            self.settle(found.along_m, seen);
            return;
        }

        let gap = nearest.aside_m;
        let closest = start.nearest_m.map_or(gap, |before| before.min(gap));
        start.nearest_m = Some(closest);
        // The answer with the route takes some seconds, and the bike does not wait for it.
        let against = gap < (5.0 * seen.speed).max(120.0)
            && nearest.along_m < 120.0
            && seen.speed > 3.0
            && seen.course.is_some_and(|course| {
                bearing_difference(course, self.line.bearing_at(nearest.along_m)) > 120.0
            });
        start.against_m = if against {
            start.against_m + seen.moved_m
        } else {
            0.0
        };
        // Slowly, the bike may still be finding its way out of a car park.
        if against && (start.against_m > 20.0 || seen.speed > 6.0) {
            self.state = RouteState::WrongWay;
        }
        let leaving = gap > closest + 60.0 && travelled > 80.0;
        let is_lost = match self.state {
            RouteState::WrongWay => gap > 500.0,
            _ => leaving || travelled > 500.0,
        };
        if is_lost {
            self.state = RouteState::OffRoute;
        }
    }

    fn settle(&mut self, along_m: f64, seen: &Seen) {
        self.along_m = along_m;
        self.variance = seen.sigma_m.powi(2);
        self.doubt = 0.0;
        self.elsewhere = None;
        self.state = RouteState::OnRoute;
    }

    fn keep_on(&mut self, seen: &Seen) {
        let expected = self.along_m + seen.moved_m;
        let spread = (self.variance + 4.0 + (0.08 * seen.moved_m).powi(2)).sqrt();
        let query = Query {
            position: seen.position,
            sigma_m: seen.sigma_m,
            course: seen.course_with_sigma(),
            expected: (expected, spread),
        };
        let reach = 4.0 * spread + 30.0;
        let Some(mut found) = self.line.find(expected - reach, expected + reach, &query) else {
            return;
        };
        // Turning a little before or after the estimate does not mean another road: the errors of
        // many fixes in a row can point the same way. The corner then tells the true place.
        if found.turned_deg > 25.0 {
            let spread = spread.hypot(UNSEEN_DRIFT_M);
            let wider = Query {
                expected: (expected, spread),
                ..query
            };
            let reach = 2.5 * spread;
            if let Some(corner) = self.line.find(expected - reach, expected + reach, &wider)
                && corner.turned_deg < found.turned_deg - 10.0
                && corner.aside_m < 1.8 * seen.sigma_m
            {
                found = corner;
            }
        }
        self.along_m = found.along_m;
        self.variance = 1.0 / (spread.powi(-2) + seen.sigma_m.powi(-2));

        // Standing still says nothing about the road taken, however much the position wanders.
        let weight = (seen.moved_m / 8.0).min(1.0);
        let suspicion = match seen.is_beside {
            true => BESIDE,
            false => suspicion(&found, expected, seen),
        };
        self.doubt = (self.doubt + weight * suspicion).max(0.0);

        let left = self.line.length_m() - self.along_m;
        let standing = seen.speed == 0.0;
        if left < ARRIVED_M
            || (standing && left < 2.0 * ARRIVED_M)
            || (self.doubt >= 1.0 && left < PARKING_M && seen.speed < PARKING_MPS)
        {
            self.state = RouteState::Arrived;
            return;
        }
        if self.doubt > DOUBTFUL && self.look_elsewhere(seen, 3) {
            return;
        }
        if self.elsewhere.is_some_and(|(_, times)| times > 1) {
            self.doubt = self.doubt.min(0.95);
        }
        self.state = if self.doubt >= 1.0 {
            self.elsewhere = None;
            RouteState::OffRoute
        } else if self.doubt > DOUBTFUL {
            RouteState::Doubtful
        } else {
            RouteState::OnRoute
        };
    }

    /// Takes up the route at another place after a shortcut, or after coming back to it.
    fn look_elsewhere(&mut self, seen: &Seen, times_needed: u32) -> bool {
        let found = self.line.find(
            0.0,
            self.line.length_m(),
            &Query {
                position: seen.position,
                sigma_m: seen.sigma_m,
                course: seen.course_with_sigma(),
                expected: (self.along_m, 2000.0),
            },
        );
        let Some(found) = found.filter(|m| {
            let is_apart = seen.is_beside || seen.course.is_none();
            !is_apart && m.aside_m < 1.3 * seen.sigma_m && m.turned_deg < 35.0
        }) else {
            self.elsewhere = None;
            return false;
        };
        let times = match self.elsewhere {
            Some((before, times)) if (before + seen.moved_m - found.along_m).abs() < 25.0 => {
                times + 1
            }
            _ => 1,
        };
        self.elsewhere = Some((found.along_m, times));
        if times >= times_needed {
            self.settle(found.along_m, seen);
        }
        times >= times_needed
    }
}

/// How much a fix speaks for having left the route, negative when it fits.
fn suspicion(found: &Match, expected: f64, seen: &Seen) -> f64 {
    // Tall buildings push the position far aside while the course stays right. A bike that took
    // another road turns away from the route or runs past its corner instead.
    let displaced =
        seen.course.is_some() && found.turned_deg < 15.0 && (found.along_m - expected).abs() < 10.0;
    if displaced {
        let excess = found.aside_m - 12.0 - 2.5 * seen.sigma_m;
        (excess / 200.0).clamp(-0.2, 0.15)
    } else {
        ((found.cost - ORDINARY_COST) / 8.0).clamp(-0.3, WORST_FIX)
    }
}

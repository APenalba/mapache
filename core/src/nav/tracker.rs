//! Joins everything known about where the bike is.

use std::sync::Arc;

use super::KMH;
use super::line::{Line, Match, Query};
use super::motion::Motion;
use super::odometer::Odometer;
use super::progress::{Progress, RouteState, Seen};
use super::roads::{MatchedRoad, RoadMatcher, RoadSegment};
use crate::geo::{Fix, World, bearing_difference};
use crate::route::Route;

/// Worse fixes come from phone masts and Wi-Fi, as in tunnels.
const WORST_ACCURACY_M: f64 = 60.0;
/// Phones are often wrong by more than they say.
const BEST_ACCURACY_M: f64 = 9.0;
const FIX_LOST_MS: u64 = 3500;
/// Below this the course is mostly noise.
const COURSE_MPS: f64 = 1.5;
/// In a row, to believe that the bike is on a road beside the route.
const FIXES_BESIDE: u32 = 5;
/// The map and the route may disagree here, and then another route would not help either.
const BESIDE_AGAIN_MS: u64 = 120_000;

/// Where to draw the bike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: World,
    pub heading_deg: f64,
    pub speed_mps: f64,
    /// Metres along the route while on it.
    pub along_m: Option<f64>,
    /// There is no GPS, so this comes from the speed alone.
    pub estimated: bool,
}

/// The road ahead, as far as it is known.
#[derive(Clone, Debug)]
pub struct Course {
    pub line: Arc<Line>,
    pub along_m: f64,
    /// Otherwise the road goes on past the end of the line, roughly straight.
    pub is_route: bool,
}

#[derive(Default)]
pub struct Tracker {
    odometer: Odometer,
    last_fix_ms: Option<u64>,
    /// Distance since the last fix up to a moment. Without fixes it moves on, so that a long
    /// tunnel is not added up again for every picture.
    travelled: (u64, f64),
    free: Option<Free>,
    progress: Option<(Arc<Line>, Progress)>,
    roads: RoadMatcher,
    road_line: Option<Arc<Line>>,
    /// The road that the GPS alone tells, while a route tells another one.
    seen_roads: RoadMatcher,
    fixes_beside: u32,
    /// When the bike was last taken off the route for being beside it.
    left_beside_ms: Option<u64>,
    anchor: Option<Anchor>,
    motion: Option<Motion>,
}

/// Where the bike was at the last fix, on the line it is expected to follow.
struct Anchor {
    line: Arc<Line>,
    along_m: f64,
    is_route: bool,
}

/// Position without help from a route or a map.
#[derive(Clone, Copy)]
struct Free {
    position: World,
    heading: f64,
    /// Degrees of bend per metre, positive to the right.
    bend: f64,
    variance: f64,
}

impl Tracker {
    /// Starts to follow a route, or stops with `None`.
    pub fn follow(&mut self, route: Option<&Route>) {
        self.progress = route.and_then(Line::from_route).map(|line| {
            let line = Arc::new(line);
            (line.clone(), Progress::new(line))
        });
        // On the move the bike is already some way along it, and the first turns are behind.
        if let (Some((_, progress)), Some(free), Some(last)) =
            (&mut self.progress, &self.free, self.last_fix_ms)
        {
            let speed = self.odometer.speed_at(last);
            progress.on_fix(&Seen {
                time_ms: last,
                position: free.position,
                sigma_m: BEST_ACCURACY_M,
                course: (speed > COURSE_MPS).then_some(free.heading),
                speed,
                moved_m: 0.0,
                is_beside: false,
            });
        }
        self.choose_anchor();
    }

    /// Goes on along another version of the route, if the bike is on both. A doubt stays as it was.
    pub fn renew(&mut self, route: &Route) -> bool {
        let followed = self.progress.as_ref().filter(|(_, progress)| {
            matches!(progress.state, RouteState::OnRoute | RouteState::Doubtful)
        });
        let renewed = followed.and_then(|(old, progress)| {
            let line = Arc::new(Line::from_route(route)?);
            let query = Query {
                position: old.at(progress.along_m),
                sigma_m: 1.0,
                course: None,
                // It was asked for from about here.
                expected: (0.0, 150.0),
            };
            let found = line.find(0.0, line.length_m(), &query)?;
            (found.aside_m < 20.0).then_some((line, found.along_m))
        });
        let (Some((line, along_m)), Some((old, progress))) = (renewed, &mut self.progress) else {
            return false;
        };
        progress.change_line(line.clone(), along_m);
        *old = line;
        self.choose_anchor();
        true
    }

    /// Takes a fix and the roads around it. The farther these reach, the farther
    /// [`Tracker::course`] sees without a route.
    pub fn on_fix(&mut self, fix: &Fix, roads: &[RoadSegment]) {
        let accuracy = f64::from(fix.accuracy_m);
        let valid = fix.position.lat.abs() < 85.0
            && fix.position.lon.abs() <= 180.0
            && accuracy >= 0.0
            && (accuracy <= WORST_ACCURACY_M || self.free.is_none())
            && self.last_fix_ms.is_none_or(|last| fix.time_ms > last);
        if !valid {
            return;
        }
        let position = fix.position.to_world();
        if let Some(speed) = fix.speed_mps.filter(|s| (0.0..120.0).contains(s)) {
            self.odometer.gps_speed(fix.time_ms, f64::from(speed));
        } else if let (Some(free), Some(last)) = (&self.free, self.last_fix_ms) {
            let seconds = (fix.time_ms - last) as f64 / 1000.0;
            let speed = free.position.distance_to(position) / seconds;
            self.odometer.gps_speed(fix.time_ms, speed.min(70.0));
        }
        let speed = self.odometer.speed_at(fix.time_ms);
        let mut seen = Seen {
            time_ms: fix.time_ms,
            position,
            sigma_m: accuracy.max(BEST_ACCURACY_M),
            course: fix
                .course_deg
                .map(f64::from)
                .filter(|c| c.is_finite() && speed > COURSE_MPS),
            speed,
            moved_m: self.travelled_until(fix.time_ms),
            is_beside: self.fixes_beside >= FIXES_BESIDE,
        };
        self.last_fix_ms = Some(fix.time_ms);
        self.travelled = (fix.time_ms, 0.0);
        self.odometer.forget_before(fix.time_ms);

        match &mut self.free {
            Some(free) => free.on_fix(&seen),
            None => {
                self.free = Some(Free {
                    position,
                    heading: seen.course.unwrap_or(0.0),
                    bend: 0.0,
                    variance: seen.sigma_m.powi(2),
                });
            }
        }
        if let Some((_, progress)) = &mut self.progress {
            progress.on_fix(&seen);
        }
        self.look_beside(&seen, roads);

        // The route knows better than the GPS which of two parallel roads this is.
        let on_route = self.on_route();
        if let Some((line, along_m)) = on_route {
            seen.position = line.at(along_m);
            seen.course = seen.course.map(|_| line.bearing_at(along_m));
        } else if let Some(free) = &self.free {
            seen.position = free.position;
        }
        self.roads.on_fix(&seen, roads);
        self.road_line = self.free.as_ref().and_then(|free| {
            self.roads
                .ahead(seen.position, free.heading, roads)
                .map(Arc::new)
        });
        self.choose_anchor();
    }

    /// The position alone cannot tell the route from a road some metres away, but the map knows
    /// whether there is one, and fix after fix it shows which of them the bike is on.
    fn look_beside(&mut self, seen: &Seen, roads: &[RoadSegment]) {
        let (Some((line, progress)), Some(free)) = (&self.progress, &self.free) else {
            return;
        };
        let is_near = matches!(progress.state, RouteState::OnRoute | RouteState::Doubtful);
        let is_checked = self
            .left_beside_ms
            .is_none_or(|left| seen.time_ms - left > BESIDE_AGAIN_MS);
        if !is_near || !is_checked {
            if seen.is_beside && progress.state == RouteState::OffRoute {
                self.left_beside_ms = Some(seen.time_ms);
            }
            (self.seen_roads, self.fixes_beside) = Default::default();
            return;
        }
        if seen.course.is_none() {
            return;
        }
        let seen = Seen {
            position: free.position,
            ..*seen
        };
        self.seen_roads.on_fix(&seen, roads);
        let (place, bearing) = (line.at(progress.along_m), line.bearing_at(progress.along_m));
        self.fixes_beside = match self.seen_roads.is_beside(place, bearing, roads) {
            true => self.fixes_beside + 1,
            false => 0,
        };
    }

    /// The bike's own speed, which goes on in tunnels.
    pub fn on_bike_speed(&mut self, now_ms: u64, kmh: f32) {
        if (0.0..400.0).contains(&kmh) {
            self.odometer.bike_speed(now_ms, f64::from(kmh) / KMH);
        }
    }

    /// Where the bike should be by now, when the GPS does not say it.
    pub fn estimate(&self, now_ms: u64) -> Option<World> {
        let is_riding_blind = now_ms.saturating_sub(self.last_fix_ms?) > FIX_LOST_MS
            && self.odometer.speed_at(now_ms) > 0.0;
        let anchor = self.anchor.as_ref().filter(|_| is_riding_blind)?;
        Some(
            anchor
                .line
                .at(anchor.along_m + self.travelled_until(now_ms)),
        )
    }

    /// Goes on without GPS over the roads around [`Tracker::estimate`]: the limit changes with them,
    /// and without a route they show the way after the end of those known.
    pub fn on_estimate(&mut self, now_ms: u64, roads: &[RoadSegment]) {
        const KNOWN_AHEAD_M: f64 = 200.0;
        let (Some(position), Some(anchor)) = (self.estimate(now_ms), &self.anchor) else {
            return;
        };
        let travelled_m = self.travelled_until(now_ms);
        let along_m = anchor.along_m + travelled_m;
        let heading = anchor.line.bearing_at(along_m);
        self.roads.on_fix(
            &Seen {
                time_ms: now_ms,
                position,
                sigma_m: BEST_ACCURACY_M,
                course: Some(heading),
                speed: self.odometer.speed_at(now_ms),
                moved_m: 0.0,
                is_beside: false,
            },
            roads,
        );
        if anchor.is_route || anchor.line.length_m() - along_m > KNOWN_AHEAD_M {
            return;
        }
        let ahead = self.roads.ahead(position, heading, roads);
        if let Some(line) = ahead.map(Arc::new)
            && let Some(start_m) = nearest(&line, position)
        {
            self.road_line = Some(line.clone());
            self.anchor = Some(Anchor {
                line,
                along_m: start_m - travelled_m,
                is_route: false,
            });
        }
    }

    pub fn state(&self) -> Option<RouteState> {
        self.progress.as_ref().map(|(_, progress)| progress.state)
    }

    pub fn speed_mps(&self, now_ms: u64) -> f64 {
        self.odometer.speed_at(now_ms)
    }

    /// The road the bike is on, when the map knows it.
    pub fn road(&self) -> Option<&MatchedRoad> {
        self.roads.current()
    }

    /// Metres along the route, also while it is in doubt.
    pub fn along_m(&self, now_ms: u64) -> Option<f64> {
        let (line, progress) = self.progress.as_ref()?;
        match progress.state {
            RouteState::OffRoute => None,
            RouteState::Joining | RouteState::WrongWay => Some(progress.along_m),
            RouteState::Arrived => Some(line.length_m()),
            RouteState::OnRoute | RouteState::Doubtful => {
                Some((progress.along_m + self.travelled_until(now_ms)).min(line.length_m()))
            }
        }
    }

    /// Where the route is worth drawing from: the bike's place on it, or the closest one after
    /// leaving it, to find the way back without a new route.
    pub fn route_from(&self, now_ms: u64, position: World) -> Option<f64> {
        self.along_m(now_ms).or_else(|| {
            let (line, _) = self.progress.as_ref()?;
            closest(line, position).map(|found| (found.along_m - 1000.0).max(0.0))
        })
    }

    /// The road ahead, for choosing alerts.
    pub fn course(&self, now_ms: u64) -> Option<Course> {
        // What lies ahead on the route is behind a bike that rides away from it.
        if self.state() != Some(RouteState::WrongWay)
            && let Some(along_m) = self.along_m(now_ms)
            && let Some((line, _)) = &self.progress
        {
            return Some(Course {
                line: line.clone(),
                along_m,
                is_route: true,
            });
        }
        let motion = self.motion.as_ref()?;
        let position = motion.position();
        let known = self
            .road_line
            .as_ref()
            .and_then(|line| Some((line.clone(), nearest(line, position)?)));
        let (line, along_m) = match known {
            Some(known) => known,
            None => {
                let heading = motion.heading().to_radians();
                let ahead = position.moved_by(5.0 * heading.sin(), -5.0 * heading.cos());
                (Arc::new(Line::new(&[position, ahead])?), 0.0)
            }
        };
        Some(Course {
            line,
            along_m,
            is_route: false,
        })
    }

    /// Where to draw the bike now. Meant to be called for every picture.
    pub fn pose(&mut self, now_ms: u64) -> Option<Pose> {
        let last_fix = self.last_fix_ms?;
        // Fixes also stop coming for a bike that stands still, and then nothing is lost.
        let estimated = now_ms.saturating_sub(last_fix) > FIX_LOST_MS
            && self.odometer.last_speed() > COURSE_MPS;
        // A few late readings may still change the last seconds.
        if now_ms.saturating_sub(self.travelled.0) > 6000 {
            let settled = now_ms - 3000;
            self.travelled = (settled, self.travelled_until(settled));
            self.odometer.forget_before(settled);
        }
        if estimated
            && self.anchor.as_ref().is_some_and(|a| !a.is_route)
            && self.state() == Some(RouteState::Doubtful)
            && let Some((line, progress)) = &self.progress
        {
            // With nothing more to see, the route is the best guess.
            self.anchor = Some(Anchor {
                line: line.clone(),
                along_m: progress.along_m,
                is_route: true,
            });
        }
        let anchor = self.anchor.as_ref()?;
        let speed = self.odometer.speed_at(now_ms);
        let target = (anchor.along_m + self.travelled_until(now_ms)).min(anchor.line.length_m());
        let motion = self
            .motion
            .get_or_insert_with(|| Motion::new(anchor.line.clone(), target, speed, now_ms));
        motion.change_line(&anchor.line, target);
        motion.advance(now_ms, target, speed);
        let pose = Pose {
            position: motion.position(),
            heading_deg: motion.heading(),
            speed_mps: speed,
            along_m: anchor.is_route.then(|| motion.along_m()),
            estimated,
        };
        Some(pose)
    }

    fn travelled_until(&self, time_ms: u64) -> f64 {
        let (since, metres) = self.travelled;
        metres + self.odometer.distance(since, time_ms)
    }

    fn on_route(&self) -> Option<(&Arc<Line>, f64)> {
        self.progress
            .as_ref()
            .filter(|(_, progress)| progress.state == RouteState::OnRoute)
            .map(|(line, progress)| (line, progress.along_m))
    }

    fn choose_anchor(&mut self) {
        if let Some((line, along_m)) = self.on_route() {
            self.anchor = Some(Anchor {
                line: line.clone(),
                along_m,
                is_route: true,
            });
            return;
        }
        let Some(free) = &self.free else { return };
        let on_road = self
            .road_line
            .as_ref()
            .and_then(|line| Some((line.clone(), nearest(line, free.position)?)));
        self.anchor = on_road
            .or_else(|| {
                free.line_ahead()
                    .map(|(line, along)| (Arc::new(line), along))
            })
            .map(|(line, along_m)| Anchor {
                line,
                along_m,
                is_route: false,
            });
    }
}

/// How far along `line` the closest point is, unless it is too far to be on this road.
fn nearest(line: &Line, position: World) -> Option<f64> {
    closest(line, position)
        .filter(|found| found.aside_m < 20.0)
        .map(|found| found.along_m)
}

fn closest(line: &Line, position: World) -> Option<Match> {
    let query = Query {
        position,
        sigma_m: 1.0,
        course: None,
        expected: (0.0, f64::INFINITY),
    };
    line.find(0.0, line.length_m(), &query)
}

impl Free {
    fn on_fix(&mut self, seen: &Seen) {
        if let Some((line, along)) = self.line_ahead() {
            self.position = line.at(along + seen.moved_m);
        }
        let variance = self.variance + 1.0 + (0.12 * seen.moved_m).powi(2);
        let gain = variance / (variance + seen.sigma_m.powi(2));
        self.variance = variance * (1.0 - gain);
        let (east, south) = seen.position.offset_from(self.position);
        self.position = self.position.moved_by(east * gain, south * gain);

        let Some(course) = seen.course else {
            self.bend = 0.0;
            return;
        };
        let turn = bearing_difference(course, self.heading);
        let right = (course - self.heading).rem_euclid(360.0) < 180.0;
        let turn = if right { turn } else { -turn };
        self.heading = course;
        // Slow courses are noisy, and after a gap the turn may have been anywhere.
        self.bend = if seen.speed > 3.0 && seen.moved_m < 60.0 {
            (turn / seen.moved_m.max(3.0)).clamp(-6.0, 6.0)
        } else {
            0.0
        };
    }

    /// The path expected from here, and how far along it this position is.
    fn line_ahead(&self) -> Option<(Line, f64)> {
        const BEHIND_M: f64 = 20.0;
        const STEP_M: f64 = 4.0;
        const MOST_TURN: f64 = 50.0;
        let step = |from: World, bearing: f64, metres: f64| {
            let bearing = bearing.to_radians();
            from.moved_by(metres * bearing.sin(), -metres * bearing.cos())
        };
        let mut points = vec![step(self.position, self.heading, -BEHIND_M), self.position];
        let (mut position, mut turned) = (self.position, 0.0f64);
        while self.bend.abs() > 0.2 && turned.abs() < MOST_TURN && points.len() < 20 {
            position = step(
                position,
                self.heading + turned + self.bend * STEP_M / 2.0,
                STEP_M,
            );
            turned += self.bend * STEP_M;
            points.push(position);
        }
        points.push(step(position, self.heading + turned, 1000.0));
        Some((Line::new(&points)?, BEHIND_M))
    }
}

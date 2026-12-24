use std::sync::Arc;

use crate::geo::{Fix, LatLon, World, bearing_difference};
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::nav::{RouteState, now_distance};
use crate::route::{Avoid, Place, Route};
use crate::service::{self, Provider, Subject, Turns, departure_bearing};

/// Between two requests after leaving the route. A rider who ignores it should not flood anyone.
const RETRY_MS: u64 = 8_000;
/// The last answer already began behind the bike, so the next one is likely to as well.
const WRONG_WAY_RETRY_MS: u64 = 30_000;
const TRAFFIC_EVERY_MS: u64 = 5 * 60_000;
/// An older position may be from another place, since the GPS is off between trips.
const OLD_FIX_MS: u64 = 20_000;
/// In a garage there is no newer one to wait for.
const WAIT_FOR_FIX_MS: u64 = 6_000;
/// After neither of the two could help.
const PAUSE_MS: u64 = 60_000;
/// Without news for this long, the traffic is not that of now.
const TRAFFIC_LASTS_MS: u64 = 2 * TRAFFIC_EVERY_MS + 60_000;
/// This close to the destination, a rider who leaves the route is looking for a place to park.
const PARKING_M: f32 = 80.0;
const NEAR_END_M: f64 = 150.0;
const STANDING_MS: u64 = 60_000;
/// The part of the way two routes must share to be the same roads.
const SAME: f32 = 0.9;
/// With less than this in common, the rider would not recognise the route they chose.
const ALIKE: f32 = 0.3;
/// Two routes that leave the same street are never exactly on top of each other.
const APART_M: f64 = 40.0;
/// The voice may be busy, and the position is some moments old.
const BEFORE_TURN_S: f64 = 3.0;
/// Long enough to read the arrival on the dash.
const ARRIVED_FOR_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TripState {
    Calculating,
    Ready,
    /// Nobody answered or knows a way. It goes on trying.
    Failed,
}

/// How the ride goes at the moment of asking or of an answer.
pub struct Ride {
    pub now_ms: u64,
    pub fix: Fix,
    /// `None` without a route.
    pub state: Option<RouteState>,
    /// Along the route, while the bike is on it.
    pub remaining_m: Option<f32>,
    /// The bike has gone off and the phone is not riding either.
    pub is_parked: bool,
}

/// A destination and the ways there.
pub struct Trip {
    pub destination: Place,
    pub routes: Vec<Arc<Route>>,
    pub chosen: usize,
    /// Another number means another list of routes.
    pub routes_id: u32,
    pub state: TripState,
    provider: Option<Provider>,
    /// The provider that knows no way there, so the other one is asked.
    no_way: Option<Provider>,
    is_waiting: bool,
    is_wanted: bool,
    /// Asked only for the traffic: without an answer nothing changes.
    is_refresh: bool,
    is_riders_choice: bool,
    /// The rider wants other roads than those of the last answer.
    is_anew: bool,
    /// Asked since it is not clear whether the bike has left the route.
    is_asked_in_doubt: bool,
    /// Since when a recent position is waited for.
    since_ms: u64,
    asked_ms: Option<u64>,
    /// When the traffic of the routes was read.
    traffic_ms: Option<u64>,
    /// Left of the route when the bike was last on it.
    left_m: Option<f32>,
    /// Up to where each route goes along the chosen one.
    forks_m: Vec<f32>,
    arrived_ms: Option<u64>,
    standing_ms: Option<u64>,
}

#[derive(Default)]
pub struct News {
    pub route: Option<Arc<Route>>,
    /// The route goes along the same roads as before.
    pub is_same: bool,
    pub saved_minutes: Option<u32>,
    /// The way so far is not offered any more, perhaps because it was closed.
    pub is_other_way: bool,
    pub log: String,
}

impl Trip {
    pub fn new(now_ms: u64, destination: Place) -> Self {
        Self {
            destination,
            routes: vec![],
            chosen: 0,
            routes_id: now_ms as u32,
            state: TripState::Calculating,
            provider: None,
            no_way: None,
            is_waiting: false,
            is_wanted: true,
            is_refresh: false,
            is_riders_choice: false,
            is_anew: false,
            is_asked_in_doubt: false,
            since_ms: now_ms,
            asked_ms: None,
            traffic_ms: None,
            left_m: None,
            forks_m: vec![],
            arrived_ms: None,
            standing_ms: None,
        }
    }

    /// The GPS has been off, and the bike may not be where the phone was last.
    pub fn wait_for_position(&mut self, now_ms: u64) {
        self.since_ms = now_ms;
    }

    /// The rider wants other roads. An answer that is still to come is for the old ones.
    pub fn ask_again(&mut self) {
        self.is_wanted = true;
        self.is_waiting = false;
        self.is_riders_choice = false;
        self.no_way = None;
        self.asked_ms = None;
        self.is_anew = true;
    }

    pub fn route(&self) -> Option<&Arc<Route>> {
        self.routes.get(self.chosen)
    }

    /// The traffic of now comes only from Google, and only while it answers.
    pub fn has_traffic(&self, now_ms: u64) -> bool {
        self.traffic_ms
            .is_some_and(|read_ms| now_ms.saturating_sub(read_ms) < TRAFFIC_LASTS_MS)
    }

    /// The route to change to, unless it is the one already followed.
    pub fn choose(&mut self, index: usize) -> Option<Arc<Route>> {
        let route = self.routes.get(index)?.clone();
        self.is_riders_choice = true;
        if index == self.chosen {
            return None;
        }
        // All of them begin at the same place.
        let ridden_m = |(old, left_m): (&Arc<Route>, f32)| old.length_m() - left_m;
        let ridden_m = self.route().zip(self.left_m).map_or(0.0, ridden_m);
        self.left_m = Some(route.length_m() - ridden_m);
        self.take(index);
        Some(route)
    }

    fn take(&mut self, index: usize) {
        self.chosen = index;
        self.forks_m = match self.routes.get(index) {
            Some(chosen) => self
                .routes
                .iter()
                .map(|other| fork(chosen, other))
                .collect(),
            None => vec![],
        };
    }

    /// Drops the routes that left the chosen one behind the bike. True if there were any.
    pub fn drop_passed(&mut self, remaining_m: f32) -> bool {
        let Some(along_m) = self.route().map(|route| route.length_m() - remaining_m) else {
            return false;
        };
        let is_open = |(index, fork_m): (usize, &f32)| {
            index == self.chosen || *fork_m + APART_M as f32 > along_m
        };
        let open: Vec<_> = self.forks_m.iter().enumerate().map(is_open).collect();
        if open.iter().all(|is_open| *is_open) {
            return false;
        }
        let before = open.iter().take(self.chosen).filter(|open| **open).count();
        let mut keep = open.iter();
        self.routes.retain(|_| keep.next().is_none_or(|open| *open));
        let mut keep = open.iter();
        self.forks_m
            .retain(|_| keep.next().is_none_or(|open| *open));
        self.chosen = before;
        self.routes_id = self.routes_id.wrapping_add(1);
        true
    }

    /// True once the rider has been at the destination for a while.
    pub fn arrived(&mut self, now_ms: u64) -> bool {
        now_ms.saturating_sub(*self.arrived_ms.get_or_insert(now_ms)) > ARRIVED_FOR_MS
    }

    /// Whether the bike has been standing next to the destination, wherever the route ends.
    pub fn is_parked_at_end(&mut self, now_ms: u64, position: LatLon, is_standing: bool) -> bool {
        if !is_standing || position.distance_to(self.destination.position) > NEAR_END_M {
            self.standing_ms = None;
            return false;
        }
        now_ms.saturating_sub(*self.standing_ms.get_or_insert(now_ms)) >= STANDING_MS
    }

    pub fn poll(
        &mut self,
        ride: &Ride,
        avoid: Avoid,
        lang: Lang,
        turns: &Turns,
    ) -> Option<Request> {
        let now_ms = ride.now_ms;
        let is_wrong_way = ride.state == Some(RouteState::WrongWay);
        let is_off = is_wrong_way || ride.state == Some(RouteState::OffRoute);
        if ride.state == Some(RouteState::OnRoute) && self.route().is_some() {
            // Also after finding the way back alone.
            self.state = TripState::Ready;
            self.is_asked_in_doubt = false;
        }
        self.left_m = ride.remaining_m.or(self.left_m);
        let since_ms = self.asked_ms.map(|asked| now_ms.saturating_sub(asked));
        if self.is_waiting || self.arrived_ms.is_some() {
            return None;
        }
        let is_old = now_ms.saturating_sub(ride.fix.time_ms) > OLD_FIX_MS;
        if is_old && now_ms.saturating_sub(self.since_ms) < WAIT_FOR_FIX_MS {
            return None;
        }
        let is_parking = self.left_m.is_some_and(|left| left < PARKING_M)
            && (ride.fix.position).distance_to(self.destination.position) < NEAR_END_M;
        if !self.is_wanted && self.route().is_some() && (ride.is_parked || is_parking) {
            return None;
        }
        let is_lost = is_off || ride.state == Some(RouteState::Doubtful);
        let is_due = if self.is_wanted || (is_off && self.is_asked_in_doubt) {
            true
        } else if is_wrong_way {
            since_ms.is_none_or(|since| since > WRONG_WAY_RETRY_MS)
        } else if self.route().is_none() || (is_lost && !self.is_asked_in_doubt) {
            // A doubt may last as long as a red light, and once is enough for it.
            since_ms.is_none_or(|since| since > RETRY_MS)
        } else {
            since_ms.is_none_or(|since| since > TRAFFIC_EVERY_MS)
        };
        if !is_due {
            return None;
        }
        let is_refresh = !self.is_wanted && !is_lost && self.route().is_some();
        let provider = match self.no_way {
            Some(Provider::Google) => Provider::OpenStreetMap,
            _ => turns.next(Subject::Routes, now_ms)?,
        };
        if is_refresh && provider != Provider::Google {
            return None;
        }
        self.is_refresh = is_refresh;
        self.is_asked_in_doubt = is_lost && !is_off;
        // After a failure it stays so until there is an answer.
        if is_off && self.state == TripState::Ready {
            self.state = TripState::Calculating;
        }
        (self.is_waiting, self.is_wanted) = (true, false);
        self.asked_ms = Some(now_ms);
        self.provider = Some(provider);
        Some(provider.directions(&service::Trip {
            from: ride.fix.position,
            to: self.destination.position,
            course: ride.fix.course_deg,
            avoid,
            lang,
        }))
    }

    /// `change_from_min`: minutes a quicker way must save to be taken without asking.
    pub fn answered(
        &mut self,
        ride: &Ride,
        change_from_min: Option<u8>,
        response: &Response,
        turns: &mut Turns,
    ) -> News {
        let now_ms = ride.now_ms;
        self.is_waiting = false;
        let mut news = News::default();
        let Some(provider) = self.provider else {
            return news;
        };
        let was_no_way = self.no_way.take().is_some();
        let routes = provider.routes(response).and_then(|routes| {
            service::plausible(routes, ride.fix.position, self.destination.position)
        });
        let routes = match routes {
            Ok(routes) if routes.is_empty() => {
                let asks_other = provider == Provider::Google && !self.is_refresh;
                self.no_way = asks_other.then_some(provider);
                self.is_wanted |= asks_other;
                if provider != Provider::Google {
                    self.asked_ms = Some(now_ms + TRAFFIC_EVERY_MS);
                }
                self.fail_without_route();
                news.log = format!("trip: {provider:?} knows no way");
                return news;
            }
            Ok(routes) => routes,
            Err(failure) => {
                turns.failed(Subject::Routes, provider, &failure, now_ms);
                if was_no_way {
                    // Google would only say again that it knows none.
                    self.asked_ms = Some(now_ms + PAUSE_MS);
                } else {
                    // The other provider takes over at once.
                    self.is_wanted |=
                        !self.is_refresh && turns.next(Subject::Routes, now_ms).is_some();
                }
                self.fail_without_route();
                news.log = format!("trip: {provider:?} failed, {failure:?}");
                return news;
            }
        };
        turns.succeeded(Subject::Routes, provider);
        self.state = TripState::Ready;
        self.follow_answer(ride, change_from_min, provider, routes, news)
    }

    /// Finds the roads followed so far among the new routes.
    fn follow_answer(
        &mut self,
        ride: &Ride,
        change_from_min: Option<u8>,
        provider: Provider,
        routes: Vec<Route>,
        mut news: News,
    ) -> News {
        let routes: Vec<_> = routes.into_iter().map(Arc::new).collect();
        let quickest = fastest(&routes, &ride.fix);
        // What was left of the route followed so far, to find the same roads in the answer.
        let left_m = ride.remaining_m.or(self.left_m);
        let before = self.route().cloned().zip(left_m);
        let before = before.filter(|_| !self.is_anew);
        let alike = before.as_ref().map(|(old, left_m)| {
            let from_m = old.length_m() - left_m;
            let shared = |route: &Arc<Route>| overlap(old, from_m, route);
            most_alike(&routes.iter().map(shared).collect::<Vec<_>>(), quickest)
        });
        let is_off = matches!(
            ride.state,
            Some(RouteState::OffRoute | RouteState::WrongWay)
        );
        if alike.is_some() && !is_off && provider != Provider::Google {
            news.log = "trip: the route stays, the answer has no traffic".into();
            return news;
        }
        let is_in_time = || {
            before.as_ref().is_some_and(|(old, left_m)| {
                let speed = ride.fix.speed_mps.unwrap_or(0.0).into();
                let lead_m = now_distance(speed) + speed * BEFORE_TURN_S;
                goes_along(old, old.length_m() - left_m, lead_m, &routes[quickest])
            })
        };
        let index = match (alike, ride.state) {
            (None, _) => quickest,
            (Some((same, part)), _) if is_off => {
                // Without a choice of the rider's, a new way is what they expect.
                if self.is_riders_choice && part >= ALIKE {
                    same
                } else {
                    news.is_other_way = std::mem::take(&mut self.is_riders_choice);
                    quickest
                }
            }
            (Some((same, part)), _) if part > SAME => {
                let saved_s = routes[same]
                    .duration_s
                    .saturating_sub(routes[quickest].duration_s);
                let is_worth_it =
                    change_from_min.is_some_and(|minutes| saved_s >= u32::from(minutes) * 60);
                let is_sure = ride.state != Some(RouteState::Doubtful);
                let is_wanted = is_worth_it && is_sure && !self.is_riders_choice;
                if is_wanted && same != quickest && is_in_time() {
                    news.saved_minutes = Some(saved_s / 60);
                    quickest
                } else {
                    news.is_same = true;
                    same
                }
            }
            (_, Some(RouteState::Doubtful)) => {
                news.log = "trip: the route stays until it is clear that the bike left it".into();
                return news;
            }
            _ if self.is_riders_choice || change_from_min.is_none() => {
                news.log = "trip: the rider's own route stays".into();
                return news;
            }
            // Where every way leads back, there is no junction to be late for.
            _ if goes_on(&routes[quickest], &ride.fix) && !is_in_time() => {
                news.log = "trip: the route stays, too late for the turn onto another".into();
                return news;
            }
            _ => {
                news.is_other_way = true;
                quickest
            }
        };
        self.routes = routes;
        self.routes_id = self.routes_id.wrapping_add(1);
        self.is_anew = false;
        self.traffic_ms = (provider == Provider::Google).then_some(ride.now_ms);
        self.take(index);
        let route = &self.routes[self.chosen];
        self.left_m = Some(route.length_m());
        news.log = format!(
            "trip: {provider:?} gave {} routes, {:.1} km, {} min, {} slow stretches",
            self.routes.len(),
            route.length_m() / 1000.0,
            route.duration_s / 60,
            route.traffic.len(),
        );
        news.route = Some(route.clone());
        news
    }

    fn fail_without_route(&mut self) {
        if self.state == TripState::Calculating && !self.is_wanted {
            self.state = TripState::Failed;
        }
    }
}

/// The first of the routes that does not start by turning around, if it is not much slower.
fn fastest(routes: &[Arc<Route>], fix: &Fix) -> usize {
    let limit_s = routes[0].duration_s + 180;
    routes
        .iter()
        .position(|route| goes_on(route, fix) && route.duration_s <= limit_s)
        .unwrap_or(0)
}

/// Whether the route does not start by turning around, as far as the bike's course tells.
fn goes_on(route: &Route, fix: &Fix) -> bool {
    let is_moving = fix.speed_mps.unwrap_or(0.0) > 3.0;
    let course = fix.course_deg.filter(|_| is_moving);
    let bearings = course.zip(departure_bearing(route));
    bearings.is_none_or(|(a, b)| bearing_difference(a.into(), b.into()) < 120.0)
}

/// Which route shares most of the old one, and how much. Among equals, the quickest.
fn most_alike(shared: &[f32], quickest: usize) -> (usize, f32) {
    let best = (shared.iter().copied().enumerate())
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((quickest, 0.0));
    match shared.get(quickest) {
        Some(part) if *part > best.1 - 0.05 => (quickest, *part),
        _ => best,
    }
}

/// How far two routes from the same place go together.
fn fork(route: &Route, other: &Route) -> f32 {
    const STEP_M: f32 = 25.0;
    let steps = (route.length_m() / STEP_M) as usize;
    let along = (0..steps).map(|i| i as f32 * STEP_M);
    let is_apart = |along_m: &f32| {
        let places = route.at(*along_m).zip(other.at(*along_m));
        places.is_some_and(|(a, b)| a.distance_to(b) > APART_M)
    };
    along.into_iter().find(is_apart).unwrap_or(f32::INFINITY)
}

/// The part of `route` after `from_m` that `other` also takes.
fn overlap(route: &Route, from_m: f32, other: &Route) -> f32 {
    const SAMPLES: usize = 24;
    let length_m = route.length_m() - from_m;
    let shared = (1..=SAMPLES)
        .filter_map(|i| route.at(from_m + length_m * i as f32 / SAMPLES as f32))
        .filter(|point| passes(other, *point, 25.0))
        .count();
    shared as f32 / SAMPLES as f32
}

/// Whether `other` takes the next `ahead_m` of `route` after `from_m`.
fn goes_along(route: &Route, from_m: f32, ahead_m: f64, other: &Route) -> bool {
    const APART_M: f32 = 10.0;
    // One more step, as two ways are only told apart some metres after their junction.
    (0..=(ahead_m as f32 / APART_M) as usize + 1)
        .filter_map(|i| route.at(from_m + i as f32 * APART_M))
        .all(|point| passes(other, point, APART_M.into()))
}

fn passes(route: &Route, point: World, within_m: f64) -> bool {
    route.points.windows(2).any(|pair| {
        let (east, south) = pair[1].offset_from(pair[0]);
        let (x, y) = point.offset_from(pair[0]);
        let length = (east * east + south * south).max(1e-6);
        let t = ((x * east + y * south) / length).clamp(0.0, 1.0);
        (x - east * t).hypot(y - south * t) < within_m
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ride(now_ms: u64, position: LatLon, state: Option<RouteState>, left_m: Option<f32>) -> Ride {
        Ride {
            now_ms,
            fix: Fix {
                time_ms: now_ms,
                position,
                accuracy_m: 5.0,
                speed_mps: None,
                course_deg: None,
            },
            state,
            remaining_m: left_m,
            is_parked: false,
        }
    }

    fn to(position: LatLon) -> Trip {
        let (name, detail) = (String::new(), String::new());
        Trip::new(
            0,
            Place {
                name,
                detail,
                position,
            },
        )
    }

    /// Through corners in metres east and south of the start.
    fn route(summary: &str, duration_s: u32, corners: &[(f64, f64)]) -> Route {
        let start = LatLon::new(49.6, 6.13).to_world();
        let corner = |(east, south): &(f64, f64)| start.moved_by(*east, *south);
        let points: Vec<_> = corners.iter().map(corner).collect();
        Route {
            summary: summary.into(),
            along_m: Route::measure(&points),
            points,
            duration_s,
            ..Route::default()
        }
    }

    /// The same first two kilometres, then a motorway or the road through the hills.
    fn answer() -> Vec<Route> {
        let hills = [(0.0, 0.0), (2000.0, 0.0), (5000.0, 3000.0), (9000.0, 0.0)];
        vec![
            route("motorway", 400, &[(0.0, 0.0), (9000.0, 0.0)]),
            route("hills", 800, &hills),
        ]
    }

    /// `answer` when the bike is `along_m` metres along the route it follows.
    fn hear(trip: &mut Trip, state: RouteState, along_m: f32, routes: Vec<Route>) -> News {
        let route = trip.route().unwrap();
        let place = route.at(along_m).unwrap().to_lat_lon();
        let is_on = state != RouteState::OffRoute;
        let left_m = is_on.then_some(route.length_m() - along_m);
        trip.left_m = left_m.or(trip.left_m);
        let ride = ride(0, place, Some(state), left_m);
        trip.follow_answer(&ride, Some(3), Provider::Google, routes, News::default())
    }

    fn summary(trip: &Trip) -> &str {
        &trip.route().unwrap().summary
    }

    fn new_trip() -> Trip {
        let mut trip = to(LatLon::new(49.6, 6.25));
        let start = ride(0, LatLon::new(49.6, 6.13), None, None);
        let news = trip.follow_answer(&start, None, Provider::Google, answer(), News::default());
        assert!(news.route.is_some() && !news.is_other_way);
        assert_eq!(summary(&trip), "motorway");
        trip
    }

    #[test]
    fn the_road_the_rider_chose_stays() {
        let mut trip = new_trip();
        assert!(trip.choose(1).is_some());
        for state in [RouteState::OnRoute, RouteState::Doubtful] {
            let news = hear(&mut trip, state, 500.0, answer());
            assert!(news.is_same && news.saved_minutes.is_none(), "{state:?}");
            assert_eq!(summary(&trip), "hills");
        }
        let news = hear(&mut trip, RouteState::OffRoute, 700.0, answer());
        assert!(news.route.is_some() && !news.is_same && !news.is_other_way);
        assert_eq!(summary(&trip), "hills");

        // Not offered any more: only really off it does the rider get another one, and is told.
        let motorway = || vec![answer().remove(0)];
        let news = hear(&mut trip, RouteState::OnRoute, 700.0, motorway());
        assert!(news.route.is_none() && summary(&trip) == "hills");
        let news = hear(&mut trip, RouteState::OffRoute, 3000.0, motorway());
        assert!(news.is_other_way && summary(&trip) == "motorway");
    }

    #[test]
    fn only_a_much_quicker_way_changes_a_route_nobody_chose() {
        let mut trip = new_trip();
        let with_jam = |duration_s| {
            let mut routes = answer();
            routes[0].duration_s = duration_s;
            routes.swap(0, 1);
            routes
        };
        let news = hear(&mut trip, RouteState::OnRoute, 500.0, with_jam(900));
        assert!(news.is_same && summary(&trip) == "motorway");
        let news = hear(&mut trip, RouteState::Doubtful, 500.0, with_jam(1100));
        assert!(news.is_same && summary(&trip) == "motorway");
        let news = hear(&mut trip, RouteState::OnRoute, 500.0, with_jam(1100));
        assert!(news.saved_minutes == Some(5) && summary(&trip) == "hills");
    }

    #[test]
    fn a_quicker_way_is_taken_only_before_its_junction() {
        // The hills leave the motorway after two kilometres, and standing 30 m are enough.
        for (along_m, changes) in [(1900.0, true), (1980.0, false), (2100.0, false)] {
            let mut trip = new_trip();
            let mut routes = answer();
            routes[0].duration_s = 1100;
            routes.swap(0, 1);
            let news = hear(&mut trip, RouteState::OnRoute, along_m, routes.clone());
            assert_eq!(news.saved_minutes.is_some(), changes, "{along_m}");
            assert_eq!(news.is_same, !changes);
            assert_eq!(
                trip.route().unwrap().duration_s,
                if changes { 800 } else { 1100 }
            );

            let mut trip = new_trip();
            routes.truncate(1);
            let news = hear(&mut trip, RouteState::OnRoute, along_m, routes);
            assert_eq!(news.is_other_way, changes, "{along_m}");
        }
    }

    #[test]
    fn a_way_not_taken_is_offered_until_its_junction() {
        let mut trip = new_trip();
        assert!(trip.choose(1).is_some());
        let (id, length_m) = (trip.routes_id, trip.route().unwrap().length_m());
        assert!(!trip.drop_passed(length_m - 1950.0));
        assert!(trip.drop_passed(length_m - 2300.0));
        assert_eq!((summary(&trip), trip.routes.len()), ("hills", 1));
        assert!(trip.routes_id != id && !trip.drop_passed(100.0));
    }

    #[test]
    fn without_an_answer_the_traffic_gets_old_and_nobody_else_is_asked() {
        let mut turns = Turns::default();
        let mut trip = new_trip();
        trip.is_wanted = false;
        let start = LatLon::new(49.6, 6.13);
        let mut ask = |now_ms| {
            let now = ride(now_ms, start, Some(RouteState::OnRoute), Some(9000.0));
            let request = trip.poll(&now, Avoid::default(), Lang::Es, &turns);
            if request.is_some() {
                trip.answered(&now, Some(3), &Response::default(), &mut turns);
            }
            (request.is_some(), trip.has_traffic(now_ms))
        };
        assert_eq!(ask(1000), (true, true));
        assert_eq!(ask(2000), (false, true));
        assert_eq!(ask(2 * TRAFFIC_LASTS_MS), (true, false));
        assert_eq!(trip.state, TripState::Ready);
        assert_eq!(summary(&trip), "motorway");
    }

    #[test]
    fn a_long_doubt_asks_once_and_again_off_the_route() {
        let turns = Turns::default();
        let mut trip = new_trip();
        trip.is_wanted = false;
        let start = LatLon::new(49.6, 6.13);
        let mut asked = vec![];
        for second in 1..=145 {
            let state = match second {
                1..50 => RouteState::OnRoute,
                50..140 => RouteState::Doubtful,
                _ => RouteState::OffRoute,
            };
            let now = ride(second * 1000, start, Some(state), Some(9000.0));
            if trip
                .poll(&now, Avoid::default(), Lang::Es, &turns)
                .is_some()
            {
                asked.push(second);
                trip.is_waiting = false;
            }
        }
        assert_eq!(asked, [1, 50, 140]);
    }

    #[test]
    fn the_first_route_begins_where_the_rider_is_now() {
        let start = LatLon::new(49.6, 6.13);
        let asks = |second: u64, fix_ms| {
            let mut trip = to(start);
            trip.since_ms = 100_000;
            let mut now = ride(trip.since_ms + second * 1000, start, None, None);
            now.fix.time_ms = fix_ms;
            let request = trip.poll(&now, Avoid::default(), Lang::Es, &Turns::default());
            request.is_some()
        };
        assert!(!asks(1, 0));
        assert!(asks(1, 100_500));
        // In a garage no other comes.
        assert!(asks(10, 0));
    }

    #[test]
    fn a_place_without_a_way_is_asked_for_rarely() {
        let position = LatLon::new(49.6, 6.13);
        let no_way = Response {
            status: 200,
            body: b")]}'\n[[null,[],null,1]]".to_vec(),
            ..Response::default()
        };
        let mut trip = to(position);
        let (mut asked, mut turns) = (0, Turns::default());
        for now_ms in (0..5 * 60_000).step_by(500) {
            let now = ride(now_ms, position, None, None);
            if let Some(request) = trip.poll(&now, Avoid::default(), Lang::Es, &turns) {
                asked += 1;
                let is_google = request.url.contains("google");
                let silence = Response::default();
                let response = if is_google { &no_way } else { &silence };
                trip.answered(&now, Some(3), response, &mut turns);
            }
        }
        assert_eq!(trip.state, TripState::Failed);
        assert!((4..=10).contains(&asked), "{asked}");
    }
}

use std::sync::Arc;

use crate::geo::{Fix, bearing_difference};
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::nav::RouteState;
use crate::route::{Avoid, Place, Route};
use crate::service::{self, Provider, Subject, Turns, departure_bearing};

/// Between two requests after leaving the route. A rider who ignores it should not flood anyone.
const RETRY_MS: u64 = 8_000;
const TRAFFIC_EVERY_MS: u64 = 5 * 60_000;
/// After neither of the two could help.
const PAUSE_MS: u64 = 60_000;
/// Time saved that is worth another road than the rider was told.
const WORTH_CHANGING_S: u32 = 180;
/// Long enough to read the arrival on the dash.
const ARRIVED_FOR_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TripState {
    Calculating,
    Ready,
    /// Nobody answered or knows a way. It goes on trying.
    Failed,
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
    asked_ms: Option<u64>,
    arrived_ms: Option<u64>,
}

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
            asked_ms: None,
            arrived_ms: None,
        }
    }

    pub fn ask_again(&mut self) {
        self.is_wanted = true;
        self.is_riders_choice = false;
        self.no_way = None;
        self.asked_ms = None;
    }

    pub fn route(&self) -> Option<&Arc<Route>> {
        self.routes.get(self.chosen)
    }

    /// The traffic of now comes only from Google.
    pub fn has_traffic(&self) -> bool {
        self.provider == Some(Provider::Google)
    }

    pub fn choose(&mut self, index: usize) -> Option<Arc<Route>> {
        let route = self.routes.get(index)?.clone();
        (self.chosen, self.is_riders_choice) = (index, true);
        Some(route)
    }

    /// True once the rider has been at the destination for a while.
    pub fn arrived(&mut self, now_ms: u64) -> bool {
        now_ms.saturating_sub(*self.arrived_ms.get_or_insert(now_ms)) > ARRIVED_FOR_MS
    }

    pub fn poll(
        &mut self,
        now_ms: u64,
        fix: &Fix,
        state: Option<RouteState>,
        avoid: Avoid,
        lang: Lang,
        turns: &Turns,
    ) -> Option<Request> {
        if state == Some(RouteState::OnRoute) && self.route().is_some() {
            // Also after finding the way back alone.
            self.state = TripState::Ready;
        }
        let since_ms = self.asked_ms.map(|asked| now_ms.saturating_sub(asked));
        if self.is_waiting || self.arrived_ms.is_some() {
            return None;
        }
        let is_lost = matches!(state, Some(RouteState::Doubtful | RouteState::OffRoute));
        let is_due = if self.is_wanted {
            true
        } else if is_lost || self.route().is_none() {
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
        // After a failure it stays so until there is an answer.
        if state == Some(RouteState::OffRoute) && self.state == TripState::Ready {
            self.state = TripState::Calculating;
        }
        (self.is_waiting, self.is_wanted) = (true, false);
        self.asked_ms = Some(now_ms);
        self.provider = Some(provider);
        Some(provider.directions(&service::Trip {
            from: fix.position,
            to: self.destination.position,
            course: fix.course_deg,
            avoid,
            lang,
        }))
    }

    pub fn answered(
        &mut self,
        now_ms: u64,
        fix: &Fix,
        remaining_m: Option<f32>,
        response: &Response,
        turns: &mut Turns,
    ) -> News {
        self.is_waiting = false;
        let mut news = News {
            route: None,
            is_same: false,
            saved_minutes: None,
            is_other_way: false,
            log: String::new(),
        };
        let Some(provider) = self.provider else {
            return news;
        };
        let was_no_way = self.no_way.take().is_some();
        let routes = provider
            .routes(response)
            .and_then(|routes| service::plausible(routes, fix.position, self.destination.position));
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
        let routes: Vec<_> = routes.into_iter().map(Arc::new).collect();
        // On the route, this answer was asked for its traffic: stay on the same roads if possible.
        let current = remaining_m.and_then(|remaining| {
            let route = self.route()?;
            let shared = |other: &Route| overlap(route, route.length_m() - remaining, other);
            let best = routes.iter().enumerate().map(|(i, r)| (i, shared(r)));
            best.filter(|(_, part)| *part > 0.9)
                .max_by(|a, b| a.1.total_cmp(&b.1))
        });
        if remaining_m.is_none() {
            self.is_riders_choice = false;
        } else if self.is_riders_choice && current.is_none() {
            news.log = "trip: the rider's own route stays".into();
            return news;
        }
        let fastest = fastest(&routes, fix);
        self.chosen = match current {
            Some((same, _)) => {
                let saved = routes[same]
                    .duration_s
                    .saturating_sub(routes[fastest].duration_s);
                if saved > WORTH_CHANGING_S && !self.is_riders_choice {
                    news.saved_minutes = Some(saved / 60);
                    fastest
                } else {
                    news.is_same = true;
                    same
                }
            }
            None => {
                news.is_other_way = remaining_m.is_some();
                fastest
            }
        };
        self.routes = routes;
        self.routes_id = self.routes_id.wrapping_add(1);
        let route = &self.routes[self.chosen];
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
    let Some(course) = fix
        .course_deg
        .filter(|_| fix.speed_mps.unwrap_or(0.0) > 3.0)
    else {
        return 0;
    };
    let goes_on = |route: &Route| {
        departure_bearing(route)
            .is_none_or(|bearing| bearing_difference(bearing.into(), course.into()) < 120.0)
    };
    let limit_s = routes[0].duration_s + 180;
    routes
        .iter()
        .position(|route| goes_on(route) && route.duration_s <= limit_s)
        .unwrap_or(0)
}

/// The part of `route` after `from_m` that `other` also takes.
fn overlap(route: &Route, from_m: f32, other: &Route) -> f32 {
    const SAMPLES: usize = 24;
    let length_m = route.length_m() - from_m;
    let shared = (1..=SAMPLES)
        .filter_map(|i| route.at(from_m + length_m * i as f32 / SAMPLES as f32))
        .filter(|point| {
            other.points.windows(2).any(|pair| {
                let (east, south) = pair[1].offset_from(pair[0]);
                let (x, y) = point.offset_from(pair[0]);
                let length = (east * east + south * south).max(1e-6);
                let t = ((x * east + y * south) / length).clamp(0.0, 1.0);
                (x - east * t).hypot(y - south * t) < 25.0
            })
        })
        .count();
    shared as f32 / SAMPLES as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::LatLon;

    #[test]
    fn a_ride_keeps_its_route_when_the_traffic_fails_or_offers_a_quicker_one() {
        let sample = Response {
            status: 200,
            body: include_bytes!("../service/google_sample.json").into(),
            ..Response::default()
        };
        let routes = Provider::Google.routes(&sample).unwrap();
        let (slow, _) = (routes.iter().enumerate())
            .max_by_key(|(_, route)| route.duration_s)
            .unwrap();
        let start = routes[0].points[0].to_lat_lon();
        let end = routes[0].points[routes[0].points.len() - 1].to_lat_lon();
        let fix = Fix {
            time_ms: 0,
            position: start,
            accuracy_m: 5.0,
            speed_mps: None,
            course_deg: None,
        };
        let mut trip = Trip::new(
            0,
            Place {
                name: String::new(),
                detail: String::new(),
                position: end,
            },
        );
        let (on_route, avoid) = (Some(RouteState::OnRoute), Avoid::default());
        let mut turns = Turns::default();
        let ask = |trip: &mut Trip, turns: &Turns, now_ms, state| {
            trip.poll(now_ms, &fix, state, avoid, Lang::Es, turns)
                .is_some()
        };
        assert!(ask(&mut trip, &turns, 0, None));
        assert!(
            trip.answered(0, &fix, None, &sample, &mut turns)
                .route
                .is_some()
        );
        let chosen = trip.choose(slow).unwrap();
        let remaining_m = Some(chosen.length_m());

        let mut now_ms = TRAFFIC_EVERY_MS + 1;
        assert!(ask(&mut trip, &turns, now_ms, on_route));
        let news = trip.answered(now_ms, &fix, remaining_m, &Response::default(), &mut turns);
        assert!(news.route.is_none());
        assert!(
            !ask(&mut trip, &turns, now_ms + 1000, on_route),
            "nobody else is asked"
        );

        now_ms += 2 * TRAFFIC_EVERY_MS;
        assert!(ask(&mut trip, &turns, now_ms, on_route));
        let news = trip.answered(now_ms, &fix, remaining_m, &sample, &mut turns);
        assert!(news.is_same && news.saved_minutes.is_none());
    }

    #[test]
    fn a_place_without_a_way_is_asked_for_rarely() {
        let position = LatLon {
            lat: 49.6,
            lon: 6.13,
        };
        let fix = Fix {
            time_ms: 0,
            position,
            accuracy_m: 5.0,
            speed_mps: None,
            course_deg: None,
        };
        let place = Place {
            name: String::new(),
            detail: String::new(),
            position,
        };
        let no_way = Response {
            status: 200,
            body: b")]}'\n[[null,[],null,1]]".to_vec(),
            ..Response::default()
        };
        let mut trip = Trip::new(0, place);
        let (mut asked, mut turns) = (0, Turns::default());
        for now_ms in (0..5 * 60_000).step_by(500) {
            let request = trip.poll(now_ms, &fix, None, Avoid::default(), Lang::Es, &turns);
            if let Some(request) = request {
                asked += 1;
                let is_google = request.url.contains("google");
                let silence = Response::default();
                trip.answered(
                    now_ms,
                    &fix,
                    None,
                    if is_google { &no_way } else { &silence },
                    &mut turns,
                );
            }
        }
        assert_eq!(trip.state, TripState::Failed);
        assert!((4..=10).contains(&asked), "{asked}");
    }
}

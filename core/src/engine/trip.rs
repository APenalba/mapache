use std::sync::Arc;

use crate::geo::{Fix, bearing_difference};
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::nav::RouteState;
use crate::route::{Avoid, Place, Route};
use crate::service::{self, Provider, Turns, departure_bearing};

/// Between two requests after leaving the route. A rider who ignores it should not flood anyone.
const RETRY_MS: u64 = 8_000;
const TRAFFIC_EVERY_MS: u64 = 5 * 60_000;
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
    pub state: TripState,
    turns: Turns,
    provider: Option<Provider>,
    /// The provider that knows no way there, so the other one is asked.
    no_way: Option<Provider>,
    is_waiting: bool,
    is_wanted: bool,
    asked_ms: Option<u64>,
    arrived_ms: Option<u64>,
}

pub struct News {
    pub route: Option<Arc<Route>>,
    /// The route goes along the same roads as before.
    pub is_same: bool,
    pub saved_minutes: Option<u32>,
    pub log: String,
}

impl Trip {
    pub fn new(_now_ms: u64, destination: Place) -> Self {
        Self {
            destination,
            routes: vec![],
            chosen: 0,
            state: TripState::Calculating,
            turns: Turns::default(),
            provider: None,
            no_way: None,
            is_waiting: false,
            is_wanted: true,
            asked_ms: None,
            arrived_ms: None,
        }
    }

    pub fn ask_again(&mut self) {
        self.is_wanted = true;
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
        self.chosen = index;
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
        let provider = match self.no_way.take() {
            Some(Provider::Google) => Provider::OpenStreetMap,
            _ => self.turns.next(now_ms)?,
        };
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
    ) -> News {
        self.is_waiting = false;
        let mut news = News {
            route: None,
            is_same: false,
            saved_minutes: None,
            log: String::new(),
        };
        let Some(provider) = self.provider else {
            return news;
        };
        let routes = match provider.routes(response) {
            Ok(routes) if routes.is_empty() => {
                self.no_way = (provider == Provider::Google).then_some(provider);
                self.is_wanted = self.no_way.is_some();
                self.fail_without_route();
                news.log = format!("trip: {provider:?} knows no way");
                return news;
            }
            Ok(routes) => routes,
            Err(failure) => {
                self.turns.failed(provider, &failure, now_ms);
                // The other provider takes over at once.
                self.is_wanted = self.turns.next(now_ms).is_some();
                self.fail_without_route();
                news.log = format!("trip: {provider:?} failed, {failure:?}");
                return news;
            }
        };
        self.turns.succeeded(provider);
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
        let fastest = fastest(&routes, fix);
        self.chosen = match current {
            Some((same, _)) => {
                let saved = routes[same]
                    .duration_s
                    .saturating_sub(routes[fastest].duration_s);
                if saved > WORTH_CHANGING_S {
                    news.saved_minutes = Some(saved / 60);
                    fastest
                } else {
                    news.is_same = true;
                    same
                }
            }
            None => fastest,
        };
        self.routes = routes;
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

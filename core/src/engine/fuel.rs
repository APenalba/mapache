use super::search::Search;
use crate::geo::LatLon;
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::route::Place;

/// Petrol stations do not move, but the bike does.
const FRESH_MS: u64 = 5 * 60_000;

/// The petrol stations around, asked for only when the rider opens their list on the dash.
#[derive(Default)]
pub struct Fuel {
    search: Search,
    asked_ms: Option<u64>,
    stations: Vec<Place>,
}

impl Fuel {
    pub fn look_for(&mut self, now_ms: u64, lang: Lang) {
        let is_fresh = |asked: u64| now_ms.saturating_sub(asked) < FRESH_MS;
        if self.stations.is_empty() || !self.asked_ms.is_some_and(is_fresh) {
            self.asked_ms = Some(now_ms);
            self.search
                .go_to_first(lang.pick("petrol station", "gasolinera"));
        }
    }

    /// The nearest first.
    pub fn stations(&self) -> &[Place] {
        &self.stations
    }

    pub fn poll(&mut self, now_ms: u64, near: Option<LatLon>, lang: Lang) -> Option<Request> {
        self.search.poll(now_ms, Some(near?), lang)
    }

    /// True if there are stations to show.
    pub fn answered(&mut self, now_ms: u64, response: &Response, near: Option<LatLon>) -> bool {
        self.search.answered(now_ms, response);
        let found = self.search.state();
        if found.searching || found.failed || found.places.is_empty() {
            return false;
        }
        self.stations = found.places.to_vec();
        if let Some(near) = near {
            let distance = |place: &Place| near.distance_to(place.position);
            self.stations
                .sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        }
        true
    }
}

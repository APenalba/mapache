use crate::geo::LatLon;
use crate::http::{Request, Response};
use crate::lang::Lang;
use crate::route::Place;
use crate::service::{Provider, Subject, Turns};

/// Petrol stations do not move, but the bike does.
const FRESH_MS: u64 = 5 * 60_000;

/// The petrol stations around, asked for only when the rider opens their list on the dash.
#[derive(Default)]
pub struct Fuel {
    is_wanted: bool,
    asked: Option<Provider>,
    found_ms: Option<u64>,
    /// What the dash shows: the rider answers with a place in this list.
    stations: Vec<Place>,
    /// Better than nothing when nobody answers.
    old: Vec<Place>,
}

impl Fuel {
    pub fn look_for(&mut self, now_ms: u64) {
        let is_fresh = |found: u64| now_ms.saturating_sub(found) < FRESH_MS;
        if !self.found_ms.is_some_and(is_fresh) && !self.is_wanted {
            self.is_wanted = true;
            if !self.stations.is_empty() {
                // They would change under the rider's finger when the new ones arrive.
                self.old = std::mem::take(&mut self.stations);
            }
        }
    }

    /// The nearest first.
    pub fn stations(&self) -> &[Place] {
        &self.stations
    }

    pub fn poll(
        &mut self,
        now_ms: u64,
        near: Option<LatLon>,
        lang: Lang,
        turns: &Turns,
    ) -> Option<Request> {
        if !self.is_wanted || self.asked.is_some() {
            return None;
        }
        let provider = turns.next(Subject::Places, now_ms)?;
        let request = provider.fuel(near?, lang);
        self.asked = Some(provider);
        Some(request)
    }

    /// True if there are stations to show.
    pub fn answered(
        &mut self,
        now_ms: u64,
        response: &Response,
        near: Option<LatLon>,
        turns: &mut Turns,
    ) -> bool {
        let Some(provider) = self.asked.take() else {
            return false;
        };
        match provider.found(response) {
            Ok(found) => {
                turns.succeeded(Subject::Places, provider);
                self.is_wanted = false;
                if !found.is_empty() {
                    (self.stations, self.found_ms) = (found, Some(now_ms));
                }
            }
            Err(failure) => {
                turns.failed(Subject::Places, provider, &failure, now_ms);
                self.is_wanted = turns.next(Subject::Places, now_ms).is_some();
            }
        }
        if self.is_wanted {
            return false;
        }
        if self.stations.is_empty() {
            self.stations = std::mem::take(&mut self.old);
        }
        if let Some(near) = near {
            let distance = |place: &Place| near.distance_to(place.position);
            self.stations
                .sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        }
        !self.stations.is_empty()
    }
}

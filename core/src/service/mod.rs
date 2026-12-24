//! Asking the outside world for routes and places.
//!
//! Google knows the traffic but offers no public interface for this, so any answer may change shape or
//! stop coming. The services built on OpenStreetMap stand behind it.

mod bend;
mod google;
mod photon;
pub mod shared;
mod turns;
mod valhalla;

use crate::geo::{LatLon, World};
use crate::http::{Failure, Request, Response};
use crate::lang::Lang;
use crate::route::{Avoid, Place, Route};

pub use bend::departure_bearing;
pub use turns::{Subject, Turns};

/// The volunteers behind the open services want to know who asks.
const USER_AGENT: &str = "Mapache (github.com/APenalba/mapache)";
/// After this, asking another service is quicker than waiting.
const TIMEOUT_MS: u32 = 8_000;

#[derive(Clone, Copy, Debug)]
pub struct Trip {
    pub from: LatLon,
    pub to: LatLon,
    /// Where the rider is heading. Google cannot be told: compare [`departure_bearing`] with it.
    pub course: Option<f32>,
    pub avoid: Avoid,
    /// For names and signs, where the service offers a choice.
    pub lang: Lang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Google,
    /// Valhalla for routes and Photon for places. No traffic.
    OpenStreetMap,
}

impl Provider {
    pub fn directions(self, trip: &Trip) -> Request {
        match self {
            Self::Google => google::directions(trip),
            Self::OpenStreetMap => valhalla::directions(trip),
        }
    }

    /// The routes in an answer to [`Provider::directions`], best first. Empty when the service works but
    /// knows no way there; another one may.
    pub fn routes(self, response: &Response) -> Result<Vec<Route>, Failure> {
        match self {
            Self::Google => google::routes(response),
            Self::OpenStreetMap => valhalla::routes(response),
        }
    }

    /// Asks for places matching a text that is still being typed.
    pub fn suggest(self, text: &str, near: LatLon, lang: Lang) -> Request {
        match self {
            Self::Google => google::suggest(text, near, lang),
            Self::OpenStreetMap => photon::search(text, Some(near), lang),
        }
    }

    pub fn suggestions(self, response: &Response) -> Result<Vec<Place>, Failure> {
        match self {
            Self::Google => google::suggestions(response),
            Self::OpenStreetMap => photon::places(response),
        }
    }

    pub fn search(self, text: &str, near: Option<LatLon>, lang: Lang) -> Request {
        match self {
            Self::Google => google::search(text, near, lang),
            Self::OpenStreetMap => photon::search(text, near, lang),
        }
    }

    /// The petrol stations around. Read the answer with [`Provider::found`].
    pub fn fuel(self, near: LatLon, lang: Lang) -> Request {
        match self {
            Self::Google => {
                google::search(lang.pick("petrol station", "gasolinera"), Some(near), lang)
            }
            Self::OpenStreetMap => photon::fuel(near, lang),
        }
    }

    pub fn found(self, response: &Response) -> Result<Vec<Place>, Failure> {
        match self {
            Self::Google => google::found(response),
            Self::OpenStreetMap => photon::places(response),
        }
    }
}

/// Only the routes that can be true. A service that changes its answers without notice may still give
/// something that reads as a route.
pub fn plausible(
    mut routes: Vec<Route>,
    rider: LatLon,
    destination: LatLon,
) -> Result<Vec<Route>, Failure> {
    let is_empty = routes.is_empty();
    routes.retain(|route| is_plausible(route, rider, destination));
    if routes.is_empty() && !is_empty {
        return Err(Failure::Unexpected("a route that cannot be"));
    }
    Ok(routes)
}

fn is_plausible(route: &Route, rider: LatLon, destination: LatLon) -> bool {
    // The nearest road may be far away in a desert or across the water.
    let near_m = 5_000.0 + rider.distance_to(destination) / 10.0;
    let is_near = |point: &World, place: LatLon| point.to_lat_lon().distance_to(place) < near_m;
    let length_m = route.length_m();
    let kmh = length_m / route.duration_s.max(1) as f32 * 3.6;
    // A queue or a traffic light says little about a short trip.
    let has_sane_speed = length_m < 2_000.0 || (2.0..200.0).contains(&kmh);
    has_sane_speed
        && route.points.iter().any(|point| is_near(point, rider))
        && (route.points.last()).is_some_and(|point| is_near(point, destination))
        && route.maneuvers.is_sorted_by(|a, b| a.along_m <= b.along_m)
}

fn get(url: String) -> Request {
    get_as(USER_AGENT, url)
}

fn get_as(agent: &str, url: String) -> Request {
    Request {
        url,
        headers: vec![("User-Agent".into(), agent.into())],
        body: None,
        timeout_ms: Some(TIMEOUT_MS),
    }
}

/// A position from outside, if it is one the map can show.
fn position(lat: f64, lon: f64) -> Option<LatLon> {
    (lat.abs() <= 85.0 && lon.abs() <= 180.0).then_some(LatLon::new(lat, lon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_somewhere_else_or_too_fast_is_a_failure() {
        let sample = Response {
            status: 200,
            body: include_bytes!("google_sample.json").into(),
            ..Response::default()
        };
        let (metz, nancy) = (LatLon::new(49.110, 6.177), LatLon::new(48.690, 6.175));
        let routes = Provider::Google.routes(&sample).unwrap();
        let check = |from, to| plausible(routes.clone(), from, to);
        assert_eq!(check(metz, nancy).unwrap().len(), routes.len());
        assert!(check(nancy, metz).is_err());
        assert!(check(metz, LatLon::new(6.175, 48.690)).is_err());

        let mut route = routes[0].clone();
        route.duration_s /= 60;
        assert!(!is_plausible(&route, metz, nancy));
    }
}

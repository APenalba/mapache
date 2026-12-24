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

use crate::geo::LatLon;
use crate::http::{Failure, Request, Response};
use crate::lang::Lang;
use crate::route::{Avoid, Place, Route};

pub use bend::departure_bearing;
pub use turns::{Subject, Turns};

const USER_AGENT: &str = "Mapache (github.com/APenalba/mapache)";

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
            Self::OpenStreetMap => photon::search(text, near, lang),
        }
    }

    pub fn suggestions(self, response: &Response) -> Result<Vec<Place>, Failure> {
        match self {
            Self::Google => google::suggestions(response),
            Self::OpenStreetMap => photon::places(response),
        }
    }

    pub fn search(self, text: &str, near: LatLon, lang: Lang) -> Request {
        match self {
            Self::Google => google::search(text, near, lang),
            Self::OpenStreetMap => photon::search(text, near, lang),
        }
    }

    /// The petrol stations around. Read the answer with [`Provider::found`].
    pub fn fuel(self, near: LatLon, lang: Lang) -> Request {
        match self {
            Self::Google => google::search(lang.pick("petrol station", "gasolinera"), near, lang),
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

fn get(url: String) -> Request {
    Request {
        url,
        headers: vec![("User-Agent".into(), USER_AGENT.into())],
        body: None,
    }
}

/// A position from outside, if it is one the map can show.
fn position(lat: f64, lon: f64) -> Option<LatLon> {
    (lat.abs() <= 85.0 && lon.abs() <= 180.0).then_some(LatLon::new(lat, lon))
}

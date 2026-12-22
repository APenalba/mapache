//! From a position once a second to what the rider sees and hears.
//!
//! [`Tracker`] says where the bike is, on a route or without one.

mod line;
mod motion;
mod odometer;
mod progress;
mod roads;
mod tracker;

pub use line::Line;
pub use progress::RouteState;
pub use roads::{MatchedRoad, RoadSegment, roads_near};
pub use tracker::{Course, Pose, Tracker};

const KMH: f64 = 3.6;

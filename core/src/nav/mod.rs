//! From a position once a second to what the rider sees and hears.
//!
//! [`Navigator`] joins the pieces: [`Tracker`] says where the bike is, [`Plan`] what comes next on
//! the route, [`Warnings`] which alerts matter, and [`Voice`] what to say about both and when.

mod line;
mod motion;
mod navigator;
mod odometer;
mod phrases;
mod plan;
mod progress;
mod roads;
mod speeding;
mod tracker;
mod voice;
mod warnings;

pub use line::Line;
pub use navigator::{Guidance, Navigator};
pub use phrases::{Utterance, describe_alert, describe_maneuver, describe_step, short_distance};
pub use plan::{Outlook, Plan, Step};
pub use progress::RouteState;
pub use roads::{MatchedRoad, RoadSegment, roads_near};
pub use speeding::Speeding;
pub use tracker::{Course, Pose, Tracker};
pub use voice::Voice;
pub use warnings::{Section, Warning, Warnings};

#[cfg(test)]
mod simulator;
#[cfg(test)]
mod tests;

const KMH: f64 = 3.6;

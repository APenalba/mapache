//! A route as the rest of the app sees it, whichever service it came from.

use crate::geo::World;

#[derive(Clone, Debug, Default)]
pub struct Route {
    /// Short description such as "A3" or "N7 and B7".
    pub summary: String,
    pub points: Vec<World>,
    /// Metres from the start at each point. Same length as `points`.
    pub along_m: Vec<f32>,
    pub maneuvers: Vec<Maneuver>,
    /// Stretches slower than usual, ordered and without overlaps.
    pub traffic: Vec<TrafficSpan>,
    /// Travel time with the traffic of now.
    pub duration_s: u32,
}

#[derive(Clone, Debug)]
pub struct Maneuver {
    pub along_m: f32,
    pub turn: Turn,
    /// The road to take, or the destination's name on arrival. May be empty.
    pub road: String,
    /// `road` is a place, as on a sign, and not the road itself.
    pub is_direction: bool,
    /// The motorway exit's number, as signed.
    pub exit: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Depart,
    Straight,
    SlightLeft,
    Left,
    SharpLeft,
    SlightRight,
    Right,
    SharpRight,
    UTurnLeft,
    UTurnRight,
    KeepLeft,
    KeepRight,
    Merge,
    ExitLeft,
    ExitRight,
    /// `exit` counts from 1. `degrees` is how far the road out bends from the road in,
    /// negative to the left, when known.
    Roundabout {
        exit: Option<u8>,
        degrees: Option<i16>,
        /// As where traffic keeps to the left.
        clockwise: bool,
    },
    Ferry,
    Arrive,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrafficSpan {
    pub from_m: f32,
    pub to_m: f32,
    pub level: Traffic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Traffic {
    Slow,
    Jam,
}

/// What a route search may avoid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Avoid {
    pub tolls: bool,
    pub motorways: bool,
    pub ferries: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// Address or town, for telling two places with the same name apart.
    pub detail: String,
    pub position: crate::geo::LatLon,
}

impl Route {
    pub fn length_m(&self) -> f32 {
        self.along_m.last().copied().unwrap_or(0.0)
    }

    /// The position `along_m` metres from the start.
    pub fn at(&self, along_m: f32) -> Option<World> {
        let next = self.along_m.partition_point(|m| *m <= along_m);
        let (Some(from), Some(to)) = (
            self.points.get(next.saturating_sub(1)),
            self.points.get(next),
        ) else {
            return self.points.last().copied();
        };
        let (start, end) = (*self.along_m.get(next.checked_sub(1)?)?, self.along_m[next]);
        let part = f64::from((along_m - start) / (end - start).max(0.01));
        let (east, south) = to.offset_from(*from);
        Some(from.moved_by(east * part, south * part))
    }

    /// The line between two distances from the start.
    pub fn stretch(&self, from_m: f32, to_m: f32) -> Vec<World> {
        let inside = self.along_m.partition_point(|m| *m <= from_m)
            ..self.along_m.partition_point(|m| *m < to_m);
        let mut line = Vec::with_capacity(inside.len() + 2);
        line.extend(self.at(from_m));
        line.extend_from_slice(self.points.get(inside).unwrap_or_default());
        line.extend(self.at(to_m));
        line
    }

    /// Builds `along_m` from the points.
    pub fn measure(points: &[World]) -> Vec<f32> {
        let mut total = 0.0;
        let mut along = Vec::with_capacity(points.len());
        for (i, point) in points.iter().enumerate() {
            if i > 0 {
                total += points[i - 1].distance_to(*point);
            }
            along.push(total as f32);
        }
        along
    }
}

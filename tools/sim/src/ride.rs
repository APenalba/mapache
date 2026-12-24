//! A rider who follows a route the way people ride: slower in bends and turns, never exactly on
//! the line the GPS says.

use mapache_core::geo::{Fix, World};
use mapache_core::route::{Route, Turn};

const ACCELERATION: f32 = 2.2;
const BRAKING: f32 = 2.8;
/// The phone reports a position this long after it was true.
const LATENCY_MS: u64 = 500;

pub struct Rider {
    route: Route,
    /// Speed allowed at every metre, in m/s.
    profile: Vec<f32>,
    pub along_m: f32,
    pub speed: f32,
    drift: (f64, f64),
    random: u64,
    past: Vec<(u64, f32, f32)>,
}

impl Rider {
    pub fn new(route: Route, cruise_kmh: f32) -> Self {
        let metres = route.length_m() as usize + 1;
        let cruise = cruise_kmh / 3.6;
        let mut profile = vec![cruise; metres];
        for (metre, speed) in profile.iter_mut().enumerate() {
            *speed = speed.min(bend_speed(&route, metre as f32));
        }
        for maneuver in &route.maneuvers {
            let limit = match maneuver.turn {
                Turn::Left | Turn::Right | Turn::SharpLeft | Turn::SharpRight => 6.0,
                Turn::Roundabout { .. } => 8.0,
                Turn::Arrive => 0.5,
                _ => cruise,
            };
            if let Some(speed) = profile.get_mut(maneuver.along_m as usize) {
                *speed = speed.min(limit);
            }
        }
        for metre in (0..metres - 1).rev() {
            let reachable = (profile[metre + 1].powi(2) + 2.0 * BRAKING).sqrt();
            profile[metre] = profile[metre].min(reachable);
        }
        Self {
            route,
            profile,
            along_m: 0.0,
            speed: 0.0,
            drift: (0.0, 0.0),
            random: 7,
            past: vec![],
        }
    }

    pub fn has_arrived(&self) -> bool {
        self.along_m + 2.0 >= self.route.length_m()
    }

    pub fn advance(&mut self, now_ms: u64, step_ms: u64) {
        let step_s = step_ms as f32 / 1000.0;
        let allowed = self.profile.get(self.along_m as usize).copied();
        self.speed = match self.has_arrived() {
            true => 0.0,
            false => (self.speed + ACCELERATION * step_s).min(allowed.unwrap_or(0.0).max(0.4)),
        };
        self.along_m = (self.along_m + self.speed * step_s).min(self.route.length_m());
        self.past.push((now_ms, self.along_m, self.speed));
        if self.past.len() > 4096 {
            self.past.drain(..2048);
        }
    }

    /// Where the phone believes it is, `noise_m` off on average.
    pub fn fix(&mut self, now_ms: u64, noise_m: f64) -> Fix {
        let then_ms = now_ms.saturating_sub(LATENCY_MS);
        let index = self.past.partition_point(|(at, ..)| *at < then_ms);
        let past = self.past.get(index).or(self.past.last());
        let (_, along_m, speed) = past.copied().unwrap_or_default();
        self.drift.0 = self.drift.0 * 0.9 + self.noise() * noise_m * 0.6;
        self.drift.1 = self.drift.1 * 0.9 + self.noise() * noise_m * 0.6;
        let position = self.at(along_m).moved_by(self.drift.0, self.drift.1);
        let course = self.at(along_m - 3.0).bearing_to(self.at(along_m + 3.0));
        Fix {
            time_ms: then_ms,
            position: position.to_lat_lon(),
            accuracy_m: noise_m as f32 + 3.0,
            speed_mps: Some(speed),
            course_deg: (speed > 1.0).then_some((course + self.noise() * 3.0) as f32),
        }
    }

    pub fn position(&self) -> World {
        self.at(self.along_m)
    }

    fn at(&self, along_m: f32) -> World {
        let along_m = along_m.clamp(0.0, self.route.length_m() - 0.1);
        self.route.at(along_m).unwrap_or_default()
    }

    /// Between -1 and 1, the same on every run.
    fn noise(&mut self) -> f64 {
        self.random = self
            .random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.random >> 33) as f64 / 2f64.powi(30) - 1.0
    }
}

/// What a relaxed lean allows where the road bends.
fn bend_speed(route: &Route, along_m: f32) -> f32 {
    let (Some(before), Some(here), Some(after)) = (
        route.at((along_m - 12.0).max(0.0)),
        route.at(along_m),
        route.at(along_m + 12.0),
    ) else {
        return f32::MAX;
    };
    let turned =
        mapache_core::geo::bearing_difference(before.bearing_to(here), here.bearing_to(after));
    let radius = 12.0 / (turned.to_radians() as f32).max(0.001);
    (4.0 * radius).sqrt().max(5.0)
}

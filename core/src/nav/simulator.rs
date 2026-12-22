//! A bike that rides along a line, and the phone that says where it is, late and not quite right.

use super::line::Line;
use crate::geo::{Fix, World};

pub const TICK_MS: u64 = 50;

pub struct Moment {
    pub time_ms: u64,
    pub along_m: f64,
    pub speed: f64,
    pub position: World,
    pub course: f64,
}

/// Rides the whole line, slowing down for bends and stopping 15 s at each of `stops` and at the end.
pub fn ride(points: &[World], top_mps: f64, stops: &[f64]) -> Vec<Moment> {
    const GRIP: f64 = 3.5;
    const BRAKE: f64 = 2.8;
    const GAS: f64 = 2.5;
    let line = Line::new(points).unwrap();
    let length = line.length_m();
    // Bikes cut the corners that maps draw.
    let place = |along: f64| {
        let origin = line.at(along);
        let sum = (-4..=4).fold((0.0, 0.0), |sum, k| {
            let (east, south) = line.at(along + f64::from(k)).offset_from(origin);
            (sum.0 + east, sum.1 + south)
        });
        origin.moved_by(sum.0 / 9.0, sum.1 / 9.0)
    };
    let mut limit: Vec<f64> = (0..=length as usize)
        .map(|m| {
            let along = m as f64;
            let bend = crate::geo::bearing_difference(
                line.bearing_at(along - 5.0),
                line.bearing_at(along + 5.0),
            );
            let radius = 10.0 / bend.to_radians().max(0.001);
            let stop = stops.iter().any(|s| (s - along).abs() < 1.0);
            if stop {
                0.3
            } else {
                (GRIP * radius).sqrt().clamp(3.0, top_mps)
            }
        })
        .collect();
    if let Some(end) = limit.last_mut() {
        *end = 0.3;
    }
    for m in (0..limit.len() - 1).rev() {
        limit[m] = limit[m].min((limit[m + 1].powi(2) + 2.0 * BRAKE).sqrt());
    }

    let dt = TICK_MS as f64 / 1000.0;
    let (mut along, mut speed, mut time_ms) = (0.0, 0.0, 10_000);
    let mut stops = [stops, &[length - 1.0]].concat();
    let mut moments = Vec::new();
    while !stops.is_empty() {
        speed = (speed + GAS * dt).min(limit[along as usize]);
        along += speed * dt;
        let (here, next) = (place(along), place(along + 1.0));
        let course = here.bearing_to(next);
        let waits = match stops.iter().position(|s| along >= *s) {
            Some(index) => {
                stops.remove(index);
                300
            }
            None => 0,
        };
        for wait in 0..=waits {
            if wait > 0 {
                speed = 0.0;
            }
            moments.push(Moment {
                time_ms,
                along_m: along,
                speed,
                position: here,
                course,
            });
            time_ms += TICK_MS;
        }
    }
    moments
}

pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.uniform()).sum::<f64>() - 6.0
    }
}

/// One fix a second with the time it arrives. Most of the error drifts slowly, as in reality.
pub fn fixes(ride: &[Moment], sigma_m: f64, noise: &mut Noise) -> Vec<(u64, Fix)> {
    const KEPT: f64 = 0.95;
    let mut drift = [noise.normal(), noise.normal()];
    ride.iter()
        .step_by((1000 / TICK_MS) as usize)
        .map(|moment| {
            for axis in &mut drift {
                *axis = *axis * KEPT + noise.normal() * (1.0 - KEPT * KEPT).sqrt();
            }
            let [east, south] = drift.map(|d| sigma_m * (0.9 * d + 0.44 * noise.normal()));
            let speed = (moment.speed + 0.3 * noise.normal()).max(0.0);
            let course = moment.course + noise.normal() * (2.0 + 15.0 / speed.max(1.0));
            let fix = Fix {
                time_ms: moment.time_ms,
                position: moment.position.moved_by(east, south).to_lat_lon(),
                accuracy_m: sigma_m as f32,
                speed_mps: Some(speed as f32),
                course_deg: (speed > 0.5).then_some(course.rem_euclid(360.0) as f32),
            };
            let late = 500 + (noise.uniform() * 500.0) as u64;
            (moment.time_ms + late, fix)
        })
        .collect()
}

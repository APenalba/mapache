//! Turns targets that arrive once a second into movement without steps.

use std::sync::Arc;

use super::line::Line;
use crate::geo::{World, bearing_difference};

/// How eagerly the picture closes a gap to the target, per second.
const PULL: f64 = 1.6;
const PULL_ASIDE: f64 = 1.6;
const TURN_PULL: f64 = 6.0;
/// Degrees per second, a little more than a bike can do at a junction.
const FASTEST_TURN: f64 = 130.0;
/// Farther than this from where the bike is, sliding there would take longer than it is worth.
const TELEPORT_M: f64 = 400.0;
const STEP_S: f64 = 0.05;
const MAX_CATCH_UP_S: f64 = 3.0;

pub struct Motion {
    line: Arc<Line>,
    along_m: f64,
    speed: f64,
    /// East and south from the line, with their speeds. Fades out after a change of line.
    aside: [f64; 2],
    aside_speed: [f64; 2],
    heading: f64,
    time_ms: u64,
}

impl Motion {
    pub fn new(line: Arc<Line>, along_m: f64, speed: f64, now_ms: u64) -> Self {
        Self {
            heading: line.bearing_at(along_m),
            line,
            along_m,
            speed,
            aside: [0.0; 2],
            aside_speed: [0.0; 2],
            time_ms: now_ms,
        }
    }

    pub fn along_m(&self) -> f64 {
        self.along_m
    }

    pub fn heading(&self) -> f64 {
        self.heading
    }

    pub fn position(&self) -> World {
        self.line
            .at(self.along_m)
            .moved_by(self.aside[0], self.aside[1])
    }

    /// Goes on along another line, where the bike should be at `target_m`, from where the picture
    /// is now.
    pub fn change_line(&mut self, line: &Arc<Line>, target_m: f64) {
        if Arc::ptr_eq(line, &self.line) {
            return;
        }
        let shown = self.position();
        let target = line.at(target_m);
        if shown.distance_to(target) > TELEPORT_M {
            *self = Self::new(line.clone(), target_m, self.speed, self.time_ms);
            return;
        }
        // The gap splits into a part along the line, closed by speed, and a part across it.
        let (east, south) = shown.offset_from(target);
        let bearing = line.bearing_at(target_m).to_radians();
        let gap = east * bearing.sin() - south * bearing.cos();
        self.line = line.clone();
        self.along_m = (target_m + gap).clamp(0.0, line.length_m());
        let (east, south) = shown.offset_from(line.at(self.along_m));
        self.aside = [east, south];
    }

    /// Moves the picture on to `now_ms`, when the bike should be at `target_m` with this speed.
    pub fn advance(&mut self, now_ms: u64, target_m: f64, speed: f64) {
        let elapsed = now_ms.saturating_sub(self.time_ms) as f64 / 1000.0;
        self.time_ms = self.time_ms.max(now_ms);
        if elapsed > MAX_CATCH_UP_S || (target_m - self.along_m).abs() > TELEPORT_M {
            *self = Self::new(self.line.clone(), target_m, speed, self.time_ms);
            return;
        }
        let steps = (elapsed / STEP_S).ceil();
        let dt = elapsed / steps.max(1.0);
        for step in 1..=steps as u32 {
            // The target was behind at the earlier steps.
            let gap = target_m - speed * (steps - f64::from(step)) * dt - self.along_m;
            let pull = PULL * PULL * gap + 2.0 * PULL * (speed - self.speed);
            // Ahead of the bike the picture slows down and waits, but never stops or goes back.
            self.speed = (self.speed + pull * dt).max(0.4 * speed);
            self.along_m = (self.along_m + self.speed * dt).clamp(0.0, self.line.length_m());
            for (aside, rate) in self.aside.iter_mut().zip(&mut self.aside_speed) {
                *rate -= (PULL_ASIDE * PULL_ASIDE * *aside + 2.0 * PULL_ASIDE * *rate) * dt;
                *aside += *rate * dt;
            }
        }
        let bearing = self.line.bearing_at(self.along_m);
        let turn = bearing_difference(bearing, self.heading);
        let side = if (bearing - self.heading).rem_euclid(360.0) < 180.0 {
            turn
        } else {
            -turn
        };
        let most = FASTEST_TURN * elapsed;
        let step = side * (1.0 - (-TURN_PULL * elapsed).exp());
        self.heading = (self.heading + step.clamp(-most, most)).rem_euclid(360.0);
    }
}

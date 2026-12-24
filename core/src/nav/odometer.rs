//! Distance travelled, from speeds that arrive once a second and late.

use std::collections::VecDeque;

/// A change of speed is expected to go on for this long after the last reading.
const TREND_MS: f64 = 900.0;
/// Part of the change that usually does go on.
const TREND: f64 = 0.7;
/// Without any reading for this long, each second makes it likelier that the bike has stopped, as in
/// a queue inside a tunnel.
const FADE_AFTER_MS: u64 = 30_000;
/// And after this long it is taken as stopped.
const SILENCE_MS: u64 = 120_000;
const MAX_READINGS: usize = 2000;
/// How long a reading of the bike waits for a fix of the same moment.
const BIKE_KEPT_MS: u64 = 5000;
const STANDING_MPS: f64 = 0.6;

#[derive(Default)]
pub struct Odometer {
    /// Time and speed, ordered by time.
    readings: VecDeque<(u64, f64)>,
    /// The last speeds as the bike gave them.
    bike: VecDeque<(u64, f64)>,
    /// The last one of the GPS, until it is compared.
    gps: Option<(u64, f64)>,
    /// True speed divided by what the bike says, and from how many comparisons. Nobody has seen the
    /// unit of every dash, so what the bike says counts for nothing before.
    bike_scale: Option<(f64, f64)>,
}

impl Odometer {
    pub fn gps_speed(&mut self, time_ms: u64, mps: f64) {
        self.gps = Some((time_ms, mps));
        self.compare();
        self.insert(time_ms, if mps < STANDING_MPS { 0.0 } else { mps });
    }

    pub fn bike_speed(&mut self, now_ms: u64, mps: f64) {
        self.bike.push_back((now_ms, mps));
        while (self.bike.front()).is_some_and(|&(time, _)| time + BIKE_KEPT_MS < now_ms) {
            self.bike.pop_front();
        }
        self.compare();
        if let Some((scale, _)) = self.bike_scale {
            self.insert(now_ms, mps * scale);
        }
    }

    /// A fix tells about a moment that is past, so it is compared with what the bike said just
    /// before and after it, once both are here.
    fn compare(&mut self) {
        let Some((time_ms, gps)) = self.gps else {
            return;
        };
        let index = self.bike.partition_point(|&(time, _)| time <= time_ms);
        let before = index.checked_sub(1).and_then(|i| self.bike.get(i));
        let (Some(&(before, slow)), Some(&(after, fast))) = (before, self.bike.get(index)) else {
            return;
        };
        self.gps = None;
        if after - before > 2500 {
            return;
        }
        let share = (time_ms - before) as f64 / (after - before) as f64;
        let bike = slow + (fast - slow) * share;
        let seconds = (after - before) as f64 / 1000.0;
        let is_steady = (fast - slow).abs() < 0.03 * bike * seconds.min(1.0);
        let ratio = gps / bike;
        // From kilometres taken for miles to miles taken for kilometres.
        if gps > 6.0 && is_steady && (0.5..1.8).contains(&ratio) {
            let (scale, count) = self.bike_scale.unwrap_or((ratio, 0.0));
            let count = (count + 1.0).min(60.0);
            self.bike_scale = Some((scale + (ratio - scale) / count, count));
        }
    }

    fn insert(&mut self, time_ms: u64, mps: f64) {
        let index = self.readings.partition_point(|&(time, _)| time <= time_ms);
        self.readings.insert(index, (time_ms, mps));
        if self.readings.len() > MAX_READINGS {
            self.readings.pop_front();
        }
    }

    /// Forgets readings that no distance from `time_ms` on needs.
    pub fn forget_before(&mut self, time_ms: u64) {
        while self
            .readings
            .get(1)
            .is_some_and(|&(time, _)| time + 1500 < time_ms)
        {
            self.readings.pop_front();
        }
    }

    /// Metres per second gained each second, lately.
    fn trend(&self) -> f64 {
        let Some(&(last, speed)) = self.readings.back() else {
            return 0.0;
        };
        self.readings
            .iter()
            .rev()
            .find(|(time, _)| last - time >= 800)
            .filter(|(time, _)| last - time < 2500)
            .map_or(0.0, |(time, before)| {
                (TREND * (speed - before) / (last - time) as f64 * 1000.0).clamp(-6.0, 3.0)
            })
    }

    /// Between readings the speed changes evenly. After the last one the trend goes on for a while.
    pub fn speed_at(&self, time_ms: u64) -> f64 {
        let after = self.readings.partition_point(|&(time, _)| time <= time_ms);
        match (
            after.checked_sub(1).and_then(|i| self.readings.get(i)),
            self.readings.get(after),
        ) {
            (Some(&(t0, v0)), Some(&(t1, v1))) => {
                v0 + (v1 - v0) * (time_ms - t0) as f64 / (t1 - t0) as f64
            }
            (Some(&(last, speed)), None) => {
                let ahead = time_ms - last;
                let faded = ahead.saturating_sub(FADE_AFTER_MS) as f64;
                let share = (1.0 - faded / (SILENCE_MS - FADE_AFTER_MS) as f64).max(0.0);
                share * (speed + self.trend() * (ahead as f64).min(TREND_MS) / 1000.0).max(0.0)
            }
            (None, first) => first.map_or(0.0, |&(_, speed)| speed),
        }
    }

    /// The speed when the readings stopped, with what it was changing by.
    pub fn last_speed(&self) -> f64 {
        self.readings
            .back()
            .map_or(0.0, |&(last, _)| self.speed_at(last + TREND_MS as u64))
    }

    /// Metres travelled between two moments.
    pub fn distance(&self, from_ms: u64, to_ms: u64) -> f64 {
        const STEP_MS: u64 = 100;
        let to_ms = to_ms.min(from_ms.saturating_add(SILENCE_MS));
        let mut total = 0.0;
        let mut time = from_ms;
        while time < to_ms {
            let step = STEP_MS.min(to_ms - time);
            total += self.speed_at(time + step / 2) * step as f64 / 1000.0;
            time += step;
        }
        total
    }
}

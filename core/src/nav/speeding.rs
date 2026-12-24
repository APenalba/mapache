use super::KMH;

/// The speed of now is a guess from the last readings, and after speeding up it guesses too much for
/// a moment.
const SURE_AFTER_MS: u64 = 1000;

/// Whether to mark the speed as too high.
#[derive(Default)]
pub struct Speeding {
    over: bool,
    /// Since when the speed is above the tolerance.
    since_ms: Option<u64>,
}

impl Speeding {
    pub fn update(&mut self, now_ms: u64, speed_mps: f64, limit_kmh: Option<u8>) -> bool {
        let is_over = limit_kmh.is_some_and(|limit| {
            let excess = speed_mps * KMH - f64::from(limit);
            // Holding the speed right at the limit must not make the mark blink.
            excess > if self.over { 1.0 } else { tolerance(limit) }
        });
        if !is_over {
            self.since_ms = None;
        }
        self.over =
            is_over && now_ms.saturating_sub(*self.since_ms.get_or_insert(now_ms)) >= SURE_AFTER_MS;
        self.over
    }
}

fn tolerance(limit_kmh: u8) -> f64 {
    (f64::from(limit_kmh) * 0.05).max(3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_over_the_limit_is_not_speeding() {
        let mut speeding = Speeding::default();
        let mut at = |now_ms, kmh: f64| speeding.update(now_ms, kmh / KMH, Some(50));
        assert!(!at(0, 54.0) && !at(900, 54.0) && !at(950, 50.0));
        assert!(!at(1000, 54.0) && !at(1900, 54.0) && at(2000, 54.0));
        assert!(at(2100, 52.0), "once marked, until it is clearly over");
        assert!(!at(2200, 50.0));
    }
}

use super::KMH;

/// Whether to mark the speed as too high.
#[derive(Default)]
pub struct Speeding {
    over: bool,
}

impl Speeding {
    pub fn update(&mut self, speed_mps: f64, limit_kmh: Option<u8>) -> bool {
        self.over = limit_kmh.is_some_and(|limit| {
            let excess = speed_mps * KMH - f64::from(limit);
            // Holding the speed right at the limit must not make the mark blink.
            excess > if self.over { 1.0 } else { tolerance(limit) }
        });
        self.over
    }
}

pub(super) fn tolerance(limit_kmh: u8) -> f64 {
    (f64::from(limit_kmh) * 0.05).max(3.0)
}

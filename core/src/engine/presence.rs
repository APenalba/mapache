/// A trip nobody rides for this long is over, wherever the bike was left.
const TRIP_LASTS_MS: u64 = 3 * 3_600_000;
const AFTER_RIDING_MS: u64 = 10 * 60_000;
const AFTER_LOOKING_MS: u64 = 60_000;
/// Nobody walks at this speed.
const RIDING_MPS: f64 = 15.0 / 3.6;
/// Enough for a ride without a dash that is stuck in a jam.
const MOVING_MPS: f64 = 2.0;

/// Whether the ride is still going. The trip, the voice and the GPS all end by what it says.
#[derive(Default)]
pub struct Presence {
    /// When the dash was last there or the phone last moved like a bike.
    rode_ms: u64,
    needed_until_ms: u64,
    is_parked: bool,
}

impl Presence {
    pub fn trip_started(&mut self, now_ms: u64) {
        self.rode_ms = now_ms;
        self.needed_until_ms = self.needed_until_ms.max(now_ms + AFTER_RIDING_MS);
    }

    /// Look at this before [`Presence::update`]: after a night, that one starts a new ride.
    pub fn is_trip_over(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.rode_ms) > TRIP_LASTS_MS
    }

    pub fn update(&mut self, now_ms: u64, has_dash: bool, has_trip: bool, speed_mps: f64) {
        let least_mps = if self.is_parked {
            RIDING_MPS
        } else {
            MOVING_MPS
        };
        let is_riding = has_dash || speed_mps > least_mps;
        if is_riding {
            self.rode_ms = now_ms;
            self.is_parked = false;
        }
        if is_riding && (has_dash || has_trip) {
            self.needed_until_ms = self.needed_until_ms.max(now_ms + AFTER_RIDING_MS);
        }
    }

    pub fn looked_at(&mut self, now_ms: u64) {
        self.needed_until_ms = self.needed_until_ms.max(now_ms + AFTER_LOOKING_MS);
    }

    /// The dash went away, or nobody knows whether the rider is on the bike.
    pub fn park(&mut self) {
        self.is_parked = true;
    }

    /// Nobody has ridden since [`Presence::park`]: the phone keeps quiet.
    pub fn is_parked(&self) -> bool {
        self.is_parked
    }

    pub fn needs_position(&self, now_ms: u64) -> bool {
        now_ms < self.needed_until_ms
    }
}

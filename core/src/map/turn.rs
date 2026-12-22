use crate::http::Failure;

/// How long to wait after a failure that may pass, or one that will not.
const SHORT_PAUSE_MS: u64 = 15_000;
pub const LONG_PAUSE_MS: u64 = 10 * 60_000;

/// When something may be asked for.
#[derive(Clone, Copy, Default)]
pub struct Turn {
    asked: bool,
    not_before: u64,
}

impl Turn {
    /// Asked for now, and again after `patience_ms` without an answer.
    pub fn ask(now_ms: u64, patience_ms: u64) -> Self {
        Self {
            asked: true,
            not_before: now_ms + patience_ms,
        }
    }

    pub fn not_before(not_before: u64) -> Self {
        Self {
            asked: false,
            not_before,
        }
    }

    pub fn after(result: &Result<(), Failure>, now_ms: u64) -> Self {
        let pause = match result {
            Ok(()) => 0,
            Err(Failure::Unreachable) => SHORT_PAUSE_MS,
            Err(_) => LONG_PAUSE_MS,
        };
        Self::not_before(now_ms + pause)
    }

    /// Not to be asked for again on this ride.
    pub fn is_far(self, now_ms: u64) -> bool {
        self.not_before > now_ms + LONG_PAUSE_MS
    }

    pub fn is_due(self, now_ms: u64) -> bool {
        self.not_before <= now_ms
    }

    pub fn in_flight(self, now_ms: u64) -> bool {
        self.asked && !self.is_due(now_ms)
    }
}

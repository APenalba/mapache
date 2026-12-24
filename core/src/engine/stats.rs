use std::collections::VecDeque;

const REPORT_EVERY_MS: u64 = 10_000;
/// A picture that takes longer is a visible stop.
const STALL_MS: u64 = 400;

struct Shown {
    at_ms: u64,
    took_ms: u64,
    bytes: usize,
}

/// How the link is doing, for the log and the phone's screen.
#[derive(Default)]
pub struct Stats {
    /// The pictures of the last seconds.
    shown: VecDeque<Shown>,
    /// Links that ended before the dash had greeted.
    failures: VecDeque<u64>,
    opened_ms: u64,
    reported_ms: u64,
    pub bike_kmh: Option<f32>,
}

impl Stats {
    pub fn opened(&mut self, now_ms: u64) {
        self.opened_ms = now_ms;
        self.shown.clear();
    }

    /// The dash accepted us, so nobody else has it.
    pub fn greeted(&mut self) {
        self.failures.clear();
    }

    pub fn closed(&mut self, now_ms: u64, was_ready: bool) {
        self.bike_kmh = None;
        self.shown.clear();
        if was_ready {
            self.failures.clear();
        } else {
            self.failures.push_back(now_ms);
        }
    }

    /// Another app takes the link again and again.
    pub fn is_contested(&self, now_ms: u64) -> bool {
        let recent = |at: &&u64| now_ms.saturating_sub(**at) < 60_000;
        self.failures.iter().filter(recent).count() >= 3
    }

    /// Whether the map has just stood still for a moment.
    pub fn picture_shown(&mut self, now_ms: u64, took_ms: u64, bytes: usize) -> bool {
        self.failures.clear();
        let before_ms = self.shown.back().map_or(0, |last| last.took_ms);
        self.shown.push_back(Shown {
            at_ms: now_ms,
            took_ms,
            bytes,
        });
        self.forget_old(now_ms);
        took_ms > STALL_MS && before_ms <= STALL_MS
    }

    pub fn is_shown(&self, now_ms: u64) -> bool {
        self.shown
            .back()
            .is_some_and(|last| last.at_ms + 3000 > now_ms)
    }

    fn forget_old(&mut self, now_ms: u64) {
        let is_old = |picture: &mut Shown| picture.at_ms + REPORT_EVERY_MS < now_ms;
        while self.shown.pop_front_if(is_old).is_some() {}
    }

    pub fn report(&mut self, now_ms: u64) -> Option<String> {
        self.forget_old(now_ms);
        if self.shown.is_empty() || now_ms < self.reported_ms + REPORT_EVERY_MS {
            return None;
        }
        self.reported_ms = now_ms;
        let middle = |mut values: Vec<u64>| {
            values.sort_unstable();
            values.get(values.len() / 2).copied().unwrap_or_default()
        };
        let took = self.shown.iter().map(|picture| picture.took_ms);
        let sizes = self.shown.iter().map(|picture| picture.bytes as u64);
        // With the times it tells a slow link from a quick one that answers late.
        let after = self.shown.iter().skip(1);
        let between = after.zip(&self.shown).map(|(b, a)| b.at_ms - a.at_ms);
        Some(format!(
            "dash: {:.1}/s, {} bytes ({} in all), {} ms (slowest {}), {} ms between answers",
            self.shown.len() as f32 * 1000.0
                / REPORT_EVERY_MS.min(now_ms - self.opened_ms).max(1) as f32,
            middle(sizes.clone().collect()),
            sizes.sum::<u64>(),
            middle(took.clone().collect()),
            took.max().unwrap_or_default(),
            middle(between.collect()),
        ))
    }
}

use std::collections::VecDeque;

const REPORT_EVERY_MS: u64 = 10_000;
/// A picture that takes longer is a visible stop.
const STALL_MS: u64 = 400;

/// How the link is doing, for the log and the phone's screen.
#[derive(Default)]
pub struct Stats {
    /// When the last pictures were shown and how long they took.
    shown: VecDeque<(u64, u64)>,
    sizes: VecDeque<usize>,
    /// Links that ended before the dash had greeted.
    failures: VecDeque<u64>,
    opened_ms: u64,
    reported_ms: u64,
    pub bike_kmh: Option<f32>,
    pub trial_lines: usize,
}

impl Stats {
    pub fn opened(&mut self, now_ms: u64) {
        self.opened_ms = now_ms;
        self.shown.clear();
        self.sizes.clear();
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

    pub fn picture_sent(&mut self, bytes: usize) {
        self.sizes.push_back(bytes);
        if self.sizes.len() > 100 {
            self.sizes.pop_front();
        }
    }

    /// Whether the map has just stood still for a moment.
    pub fn picture_shown(&mut self, now_ms: u64, took_ms: u64) -> bool {
        self.failures.clear();
        let before_ms = self.shown.back().map_or(0, |(_, took)| *took);
        self.shown.push_back((now_ms, took_ms));
        while self
            .shown
            .front()
            .is_some_and(|(at, _)| at + REPORT_EVERY_MS < now_ms)
        {
            self.shown.pop_front();
        }
        took_ms > STALL_MS && before_ms <= STALL_MS
    }

    pub fn is_shown(&self, now_ms: u64) -> bool {
        self.shown.back().is_some_and(|(at, _)| at + 3000 > now_ms)
    }

    pub fn pictures_per_second(&self, now_ms: u64) -> f32 {
        let recent = self
            .shown
            .iter()
            .rev()
            .take_while(|(at, _)| at + 2000 > now_ms);
        recent.count() as f32 / 2.0
    }

    pub fn picture_bytes(&self) -> usize {
        self.sizes.iter().sum::<usize>() / self.sizes.len().max(1)
    }

    pub fn report(&mut self, now_ms: u64) -> Option<String> {
        if self.shown.is_empty() || now_ms < self.reported_ms + REPORT_EVERY_MS {
            return None;
        }
        self.reported_ms = now_ms;
        let mut times: Vec<_> = self.shown.iter().map(|(_, took)| *took).collect();
        times.sort_unstable();
        Some(format!(
            "dash: {:.1}/s, {} bytes, {} ms (slowest {})",
            times.len() as f32 * 1000.0
                / REPORT_EVERY_MS.min(now_ms - self.opened_ms).max(1) as f32,
            self.picture_bytes(),
            times[times.len() / 2],
            times[times.len() - 1],
        ))
    }
}

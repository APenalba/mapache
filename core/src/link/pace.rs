//! Decides when to send the next picture and how large it may be.
//!
//! The link takes a fixed time per picture plus a time per byte, and both change while riding. The
//! picture's size is the only thing we control, so it follows the rate the dash really achieves.

use std::collections::VecDeque;

const TARGET_INTERVAL_MS: f32 = 48.0;
/// Below this, text stops being readable. Above it, a sharper picture is not worth the wait.
const SIZE_RANGE: std::ops::RangeInclusive<f32> = 2000.0..=4200.0;
/// An acknowledgement this late is not coming.
const LOST_AFTER_MS: u64 = 2000;
/// A pause this long lets the Bluetooth link fall asleep.
const QUIET_MS: u64 = 150;

struct InFlight {
    sequence: u16,
    sent_ms: u64,
    /// The link was in use just before, so the timing says something about its speed. After a quiet
    /// spell Bluetooth needs up to half a second to wake up.
    link_awake: bool,
}

pub struct Pace {
    /// Pictures sent and not yet acknowledged that the link may hold.
    pub window: usize,
    in_flight: VecDeque<InFlight>,
    last_ack_ms: Option<u64>,
    interval_ms: f32,
    size: f32,
    pub lost: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            window: 2,
            in_flight: VecDeque::new(),
            last_ack_ms: None,
            interval_ms: TARGET_INTERVAL_MS,
            size: 2600.0,
            lost: 0,
        }
    }
}

impl Pace {
    pub fn has_room(&mut self, now_ms: u64) -> bool {
        while let Some(oldest) = self.in_flight.front()
            && now_ms.saturating_sub(oldest.sent_ms) > LOST_AFTER_MS
        {
            self.in_flight.pop_front();
            self.last_ack_ms = None;
            self.lost += 1;
        }
        self.in_flight.len() < self.window
    }

    pub fn sent(&mut self, now_ms: u64, sequence: u16) {
        self.in_flight.push_back(InFlight {
            sequence,
            sent_ms: now_ms,
            link_awake: self
                .last_ack_ms
                .is_some_and(|last| now_ms.saturating_sub(last) < QUIET_MS),
        });
    }

    /// Returns the time the picture took, or `None` for a number that is not waiting.
    pub fn acknowledged(&mut self, now_ms: u64, sequence: u16) -> Option<u64> {
        let index = self
            .in_flight
            .iter()
            .position(|picture| picture.sequence == sequence)?;
        // The dash answers in order: anything older was received, only its answer got lost.
        let answered = index as f32 + 1.0;
        let picture = self.in_flight.drain(..=index).next_back()?;
        if let Some(last) = self.last_ack_ms.replace(now_ms)
            && picture.link_awake
        {
            // Bursts bring several answers at once. Averaged over time they do no harm.
            let interval = now_ms.saturating_sub(last) as f32 / answered;
            self.interval_ms += (interval.min(400.0) - self.interval_ms) * 0.06;
            let error = (TARGET_INTERVAL_MS - self.interval_ms) / TARGET_INTERVAL_MS;
            self.size = (self.size * (1.0 + 0.03 * error.clamp(-1.0, 1.0)))
                .clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end());
        }
        Some(now_ms.saturating_sub(picture.sent_ms))
    }

    pub fn is_idle(&self) -> bool {
        self.in_flight.is_empty()
    }

    /// Bytes the next picture of a moving map should have.
    pub fn target_size(&self) -> usize {
        self.size as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a link where a picture takes `fixed_ms` plus `ms_per_kb` and returns the size and the
    /// interval where it settles. Answers are held back to the next multiple of `burst_ms`.
    fn settle(fixed_ms: f32, ms_per_kb: f32, burst_ms: u64) -> (usize, f32) {
        let (mut pace, mut now, mut link_free) = (Pace::default(), 0u64, 0f32);
        let mut answers: VecDeque<(u64, u16)> = VecDeque::new();
        let (mut sequence, mut last) = (0, 0);
        while sequence < 3000 {
            while let Some((at, number)) = answers.front().copied()
                && at <= now
            {
                answers.pop_front();
                pace.acknowledged(now, number);
                last = now;
            }
            if pace.has_room(now) {
                sequence += 1;
                let took = fixed_ms + ms_per_kb * pace.target_size() as f32 / 1024.0;
                link_free = link_free.max(now as f32) + took;
                answers.push_back(((link_free as u64).next_multiple_of(burst_ms), sequence));
                pace.sent(now, sequence);
            }
            now += 1;
        }
        assert_eq!(pace.lost, 0);
        (pace.target_size(), last as f32 / 3000.0)
    }

    #[test]
    fn size_follows_the_link_and_ignores_bursts() {
        let (fast, _) = settle(15.0, 7.0, 1);
        let (slow, _) = settle(15.0, 25.0, 1);
        assert_eq!(fast, 4200);
        assert_eq!(slow, 2000);
        let (steady, _) = settle(18.0, 10.0, 1);
        let (bursts, _) = settle(18.0, 10.0, 90);
        assert!((2700..3500).contains(&steady), "{steady}");
        assert!(steady.abs_diff(bursts) < 500, "{steady} and {bursts}");
    }

    #[test]
    fn lost_answers_do_not_stop_the_map() {
        let mut pace = Pace::default();
        pace.sent(0, 1);
        pace.sent(10, 2);
        assert!(!pace.has_room(1000));
        assert_eq!(pace.acknowledged(1100, 2), Some(1090));
        assert!(pace.is_idle());
        assert_eq!(pace.acknowledged(1110, 1), None);
        pace.sent(1200, 3);
        pace.sent(1210, 4);
        assert!(pace.has_room(3201));
        assert_eq!(pace.lost, 1);
    }
}

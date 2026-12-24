//! Decides when to send the next picture and how large it may be.
//!
//! The link takes a fixed time per picture plus a time per byte, and both change while riding. The
//! picture's size is the only thing we control, so it follows the rate the dash really achieves.

use std::collections::VecDeque;

/// One answer that takes longer than this many intervals is a stall: the next ones will be as fast
/// as before, so it must not cost sharpness.
const STALL: f32 = 3.0;
/// Pictures sent and not yet acknowledged. With fewer the link idles, with more the map runs late.
const WINDOW: usize = 3;
/// Up to these times per picture the link gets three at once and two. When it is slower, as during a
/// call, they would only wait for each other and show where the bike was a second ago.
const THREE_UP_TO_MS: u64 = 100;
const TWO_UP_TO_MS: u64 = 200;
/// With one picture at a time, a link that is quick but answers late does nothing for most of the
/// time. This many times fewer pictures than before give that away.
const WAITS_IN_VAIN: u64 = 2;
/// The link may have changed since: time to see again what one at a time gives.
const TRY_AGAIN_MS: u64 = 60_000;
/// Enough for one stall, which holds up as many pictures as are on their way, to change nothing.
const REMEMBERED: usize = 2 * WINDOW + 1;
/// An acknowledgement this late is not coming.
const LOST_AFTER_MS: u64 = 2000;
/// A pause this long lets the Bluetooth link fall asleep.
const QUIET_MS: u64 = 150;

/// What the rider prefers when the link cannot give both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Smooth,
    #[default]
    Balanced,
    Sharp,
}

impl Quality {
    fn interval_ms(self) -> f32 {
        match self {
            Self::Smooth => 42.0,
            Self::Balanced => 50.0,
            Self::Sharp => 66.0,
        }
    }

    /// Below 3 KB text stops being readable. And most of a picture's time does not depend on its
    /// size: 800 bytes less save some 5 ms, too few to give sharpness away unless asked to.
    fn smallest(self) -> f32 {
        match self {
            Self::Smooth => 3000.0,
            Self::Balanced | Self::Sharp => 3800.0,
        }
    }

    /// A sharper picture than this is not worth its wait.
    fn largest(self) -> f32 {
        match self {
            Self::Smooth => 3800.0,
            Self::Balanced => 5000.0,
            Self::Sharp => 6500.0,
        }
    }
}

struct InFlight {
    sequence: u16,
    sent_ms: u64,
    bytes: usize,
    /// How many were on their way with this one, itself included.
    queued: u64,
    /// The link was in use just before, so the timing says something about its speed. After a quiet
    /// spell Bluetooth needs up to half a second to wake up.
    link_awake: bool,
}

/// The latest of some times.
#[derive(Default)]
struct Recent(VecDeque<u64>);

impl Recent {
    fn push(&mut self, ms: u64) {
        self.0.push_back(ms);
        if self.0.len() > REMEMBERED {
            self.0.pop_front();
        }
    }

    /// The middle one, once there are enough of them.
    fn usual(&self) -> Option<u64> {
        let mut sorted: Vec<_> = self.0.iter().copied().collect();
        sorted.sort_unstable();
        (sorted.len() == REMEMBERED).then(|| sorted[REMEMBERED / 2])
    }
}

pub struct Pace {
    quality: Quality,
    in_flight: VecDeque<InFlight>,
    last_ack_ms: Option<u64>,
    interval_ms: f32,
    /// What each of the last pictures took of the link's time.
    shares: Recent,
    /// From sending a picture to its answer.
    trips: Recent,
    /// Between answers, with several pictures on their way and with one.
    between_several: Recent,
    between_single: Recent,
    /// Since when `between_single` is being filled.
    single_since_ms: u64,
    size: f32,
    pub lost: u32,
}

impl Pace {
    pub fn new(quality: Quality) -> Self {
        Self {
            quality,
            in_flight: VecDeque::new(),
            last_ack_ms: None,
            interval_ms: quality.interval_ms(),
            shares: Recent::default(),
            trips: Recent::default(),
            between_several: Recent::default(),
            between_single: Recent::default(),
            single_since_ms: 0,
            size: (quality.smallest() + quality.largest()) / 2.0,
            lost: 0,
        }
    }

    pub fn set_quality(&mut self, quality: Quality) {
        if self.quality != quality {
            self.quality = quality;
            self.interval_ms = quality.interval_ms();
            self.size = (quality.smallest() + quality.largest()) / 2.0;
        }
    }

    pub fn has_room(&mut self, now_ms: u64) -> bool {
        while let Some(oldest) = self.in_flight.front()
            && now_ms.saturating_sub(oldest.sent_ms) > LOST_AFTER_MS
        {
            self.in_flight.pop_front();
            self.last_ack_ms = None;
            self.lost += 1;
            // Without this, a link too slow to answer in time would look as good as before.
            self.between_several.push(LOST_AFTER_MS);
            self.learn(LOST_AFTER_MS, LOST_AFTER_MS as f32);
        }
        self.in_flight.len() < self.window()
    }

    /// How many pictures may be on their way at once.
    pub fn window(&self) -> usize {
        match self.shares.usual() {
            None | Some(..=THREE_UP_TO_MS) => WINDOW,
            Some(..=TWO_UP_TO_MS) => 2,
            Some(_) if self.waits_in_vain() => WINDOW,
            Some(_) => 1,
        }
    }

    fn waits_in_vain(&self) -> bool {
        let times = (self.between_single.usual(), self.between_several.usual());
        matches!(times, (Some(single), Some(several)) if single > several * WAITS_IN_VAIN)
    }

    pub fn sent(&mut self, now_ms: u64, sequence: u16, bytes: usize) {
        self.in_flight.push_back(InFlight {
            sequence,
            sent_ms: now_ms,
            bytes,
            queued: self.in_flight.len() as u64 + 1,
            link_awake: self
                .last_ack_ms
                .is_some_and(|last| now_ms.saturating_sub(last) < QUIET_MS),
        });
    }

    /// Returns the time the picture took and its size, or `None` for a number that is not waiting.
    pub fn acknowledged(&mut self, now_ms: u64, sequence: u16) -> Option<(u64, usize)> {
        let index = self
            .in_flight
            .iter()
            .position(|picture| picture.sequence == sequence)?;
        // The dash answers in order: anything older was received, only its answer got lost.
        let answered = index as u64 + 1;
        let picture = self.in_flight.drain(..=index).next_back()?;
        let took_ms = now_ms.saturating_sub(picture.sent_ms);
        self.trips.push(took_ms);
        if let Some(last) = self.last_ack_ms.replace(now_ms)
            && picture.link_awake
        {
            // Bursts bring several answers at once. Averaged over time they do no harm.
            let interval_ms = now_ms.saturating_sub(last);
            if now_ms.saturating_sub(self.single_since_ms) > TRY_AGAIN_MS {
                self.between_single = Recent::default();
                self.single_since_ms = now_ms;
            }
            if picture.queued > 1 {
                self.between_several.push(interval_ms / answered);
            } else {
                self.between_single.push(interval_ms);
            }
            self.learn(
                took_ms / picture.queued,
                interval_ms as f32 / answered as f32,
            );
        }
        Some((took_ms, picture.bytes))
    }

    fn learn(&mut self, share_ms: u64, interval_ms: f32) {
        self.shares.push(share_ms);
        if self.shares.usual() <= Some(THREE_UP_TO_MS) {
            // What one at a time gave in the last slow spell says nothing about the next.
            self.between_single = Recent::default();
        }
        let wanted = self.quality.interval_ms();
        self.interval_ms += (interval_ms.min(wanted * STALL) - self.interval_ms) * 0.06;
        let error = (wanted - self.interval_ms) / wanted;
        self.size = (self.size * (1.0 + 0.03 * error.clamp(-1.0, 1.0)))
            .clamp(self.quality.smallest(), self.quality.largest());
    }

    /// How long a picture takes to be seen, once that is known.
    pub fn usual_trip_ms(&self) -> Option<u64> {
        self.trips.usual()
    }

    pub fn is_idle(&self) -> bool {
        self.in_flight.is_empty()
    }

    /// Nobody is going to answer what is on its way.
    pub fn forget_pictures(&mut self) {
        self.in_flight.clear();
        self.last_ack_ms = None;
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
        let (mut pace, mut now, mut link_free) = (Pace::new(Quality::Balanced), 0u64, 0f32);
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
                pace.sent(now, sequence, pace.target_size());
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
        assert_eq!(fast, 5000);
        assert_eq!(slow, 3800);
        let (steady, _) = settle(14.0, 9.0, 1);
        let (bursts, _) = settle(14.0, 9.0, 60);
        assert!((3700..4500).contains(&steady), "{steady}");
        assert!(steady.abs_diff(bursts) < 600, "{steady} and {bursts}");
    }

    #[test]
    fn a_stall_costs_no_sharpness() {
        let mut pace = Pace::new(Quality::Balanced);
        let (mut now, mut smallest) = (0, usize::MAX);
        for sequence in 1..2000u16 {
            pace.sent(now, sequence, pace.target_size());
            now += if sequence % 100 == 0 { 900 } else { 46 };
            pace.acknowledged(now, sequence);
            if sequence > 500 {
                smallest = smallest.min(pace.target_size());
            }
        }
        assert!(smallest > 4400, "{smallest}");
    }

    #[test]
    fn a_slow_link_gets_fewer_pictures_at_once() {
        let mut pace = Pace::new(Quality::Balanced);
        let (mut now, mut sequence, mut link_free) = (0, 0, 0);
        let mut answers: VecDeque<(u64, u16)> = VecDeque::new();
        // Runs until `end` and returns how long the last picture took.
        let mut ride = |end: u64, picture_ms: u64, delay_ms: u64| {
            let mut took_ms = 0;
            while now < end {
                while let Some((_, number)) = answers.pop_front_if(|(at, _)| *at <= now) {
                    if let Some((took, _)) = pace.acknowledged(now, number) {
                        took_ms = took;
                    }
                }
                while pace.has_room(now) {
                    sequence += 1;
                    pace.sent(now, sequence, pace.target_size());
                    link_free = link_free.max(now) + picture_ms;
                    answers.push_back((link_free + delay_ms, sequence));
                }
                now += 1;
            }
            (took_ms, pace.window())
        };
        assert_eq!(ride(5_000, 45, 30), (135, 3));
        assert_eq!(ride(5_040, 700, 30).1, 3, "one stall changes nothing");
        assert_eq!(ride(10_000, 45, 30).1, 3);
        assert_eq!(ride(20_000, 350, 30), (380, 1));
        assert_eq!(ride(25_000, 45, 30), (135, 3));
        assert_eq!(
            ride(45_000, 900, 30),
            (930, 1),
            "too slow for three in time"
        );
        assert_eq!(ride(50_000, 45, 30), (135, 3));
        assert_eq!(ride(80_000, 70, 1089).1, 3, "quick, but answers late");
        assert_eq!(ride(150_000, 350, 30), (380, 1));
    }

    #[test]
    fn lost_answers_do_not_stop_the_map() {
        let mut pace = Pace::new(Quality::Smooth);
        for number in 1..=3 {
            pace.sent(u64::from(number), number, 3000);
        }
        assert!(!pace.has_room(1000));
        assert_eq!(pace.acknowledged(1100, 3), Some((1097, 3000)));
        assert!(pace.is_idle());
        assert_eq!(pace.acknowledged(1110, 1), None);
        for number in 4..=6 {
            pace.sent(1200 + u64::from(number), number, 3000);
        }
        assert!(pace.has_room(3205));
        assert_eq!(pace.lost, 1);
    }
}

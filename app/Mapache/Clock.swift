import Foundation

enum Clock {
    /// Milliseconds since some moment in the past. Goes on while the phone sleeps.
    static var nowMs: UInt64 {
        clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) / 1_000_000
    }

    /// The same clock for something that happened at `date`.
    static func ms(at date: Date) -> UInt64 {
        let age = max(0, min(-date.timeIntervalSinceNow, 3600))
        let now = nowMs
        return now - min(now, UInt64(age * 1000))
    }
}

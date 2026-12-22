use super::Provider;
use crate::http::Failure;

const PROVIDERS: [Provider; 2] = [Provider::Google, Provider::OpenStreetMap];

/// Whose turn it is to be asked. A service that fails rests, longer each time, and the next one takes
/// its place at once.
#[derive(Clone, Debug, Default)]
pub struct Turns {
    rests: [Rest; PROVIDERS.len()],
}

#[derive(Clone, Copy, Debug, Default)]
struct Rest {
    failures: u32,
    until_ms: u64,
}

impl Turns {
    /// The best service that is not resting. None when all are: ask again a little later.
    pub fn next(&self, now_ms: u64) -> Option<Provider> {
        let awake = self.rests.iter().position(|rest| rest.until_ms <= now_ms)?;
        PROVIDERS.get(awake).copied()
    }

    pub fn succeeded(&mut self, provider: Provider) {
        self.rests[provider as usize] = Rest::default();
    }

    pub fn failed(&mut self, provider: Provider, failure: &Failure, now_ms: u64) {
        let (first_ms, longest_ms) = match failure {
            Failure::Unreachable => (5_000, 60_000),
            // An answer that changed shape will not change back in seconds either.
            Failure::Refused | Failure::Unexpected(_) => (5 * 60_000, 4 * 3_600_000),
        };
        let rest = &mut self.rests[provider as usize];
        let wait_ms = first_ms << rest.failures.min(10);
        rest.failures += 1;
        rest.until_ms = now_ms + wait_ms.min(longest_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_rests_google_longer_each_time_while_the_other_answers() {
        let mut turns = Turns::default();
        turns.failed(Provider::Google, &Failure::Refused, 0);
        assert_eq!(turns.next(0), Some(Provider::OpenStreetMap));
        assert_eq!(turns.next(5 * 60_000), Some(Provider::Google));

        turns.failed(Provider::Google, &Failure::Refused, 5 * 60_000);
        assert_eq!(turns.next(14 * 60_000), Some(Provider::OpenStreetMap));
        assert_eq!(turns.next(15 * 60_000), Some(Provider::Google));
    }

    #[test]
    fn without_coverage_both_are_tried_again_within_seconds() {
        let mut turns = Turns::default();
        turns.failed(Provider::Google, &Failure::Unreachable, 0);
        turns.failed(Provider::OpenStreetMap, &Failure::Unreachable, 1_000);
        assert_eq!(turns.next(1_000), None);
        assert_eq!(turns.next(5_000), Some(Provider::Google));
    }
}

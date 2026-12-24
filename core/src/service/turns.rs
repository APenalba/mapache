use super::Provider;
use crate::http::Failure;

const PROVIDERS: [Provider; 2] = [Provider::Google, Provider::OpenStreetMap];

/// What a service is asked about. An answer that changed shape for one says nothing of the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Routes,
    Places,
}

/// Whose turn it is to be asked. A service that fails rests, longer each time, and the next one takes
/// its place at once.
#[derive(Clone, Debug, Default)]
pub struct Turns {
    /// For each [`Subject`].
    rests: [[Rest; PROVIDERS.len()]; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Rest {
    failures: u32,
    until_ms: u64,
}

impl Turns {
    /// The best service that is not resting. None when all are: ask again a little later.
    pub fn next(&self, subject: Subject, now_ms: u64) -> Option<Provider> {
        let mut rests = self.rests[subject as usize].iter();
        let awake = rests.position(|rest| rest.until_ms <= now_ms)?;
        PROVIDERS.get(awake).copied()
    }

    pub fn succeeded(&mut self, subject: Subject, provider: Provider) {
        self.rests[subject as usize][provider as usize] = Rest::default();
    }

    pub fn failed(&mut self, subject: Subject, provider: Provider, failure: &Failure, now_ms: u64) {
        let (first_ms, longest_ms) = match failure {
            Failure::Unreachable => (5_000, 60_000),
            // An answer that changed shape will not change back in seconds either.
            Failure::Refused | Failure::Unexpected(_) => (5 * 60_000, 4 * 3_600_000),
        };
        let rest = &mut self.rests[subject as usize][provider as usize];
        let wait_ms = first_ms << rest.failures.min(10);
        rest.failures += 1;
        rest.until_ms = now_ms + wait_ms.min(longest_ms);
        if *failure == Failure::Refused {
            // Who refuses one question refuses them all, and insisting makes it worse.
            let rest = *rest;
            for rests in &mut self.rests {
                rests[provider as usize] = rest;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_rests_google_longer_each_time_while_the_other_answers() {
        let mut turns = Turns::default();
        turns.failed(Subject::Routes, Provider::Google, &Failure::Refused, 0);
        assert_eq!(
            turns.next(Subject::Routes, 0),
            Some(Provider::OpenStreetMap)
        );
        assert_eq!(
            turns.next(Subject::Routes, 5 * 60_000),
            Some(Provider::Google)
        );

        turns.failed(
            Subject::Routes,
            Provider::Google,
            &Failure::Refused,
            5 * 60_000,
        );
        assert_eq!(
            turns.next(Subject::Routes, 14 * 60_000),
            Some(Provider::OpenStreetMap)
        );
        assert_eq!(
            turns.next(Subject::Routes, 15 * 60_000),
            Some(Provider::Google)
        );
    }

    #[test]
    fn without_coverage_both_are_tried_again_within_seconds() {
        let mut turns = Turns::default();
        turns.failed(Subject::Routes, Provider::Google, &Failure::Unreachable, 0);
        turns.failed(
            Subject::Routes,
            Provider::OpenStreetMap,
            &Failure::Unreachable,
            1_000,
        );
        assert_eq!(turns.next(Subject::Routes, 1_000), None);
        assert_eq!(turns.next(Subject::Routes, 5_000), Some(Provider::Google));
    }
}

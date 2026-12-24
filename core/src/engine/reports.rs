use crate::waze::Status;

/// As long as the last reports are kept: before that nothing is missing.
const SILENT_MS: u64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportsNews {
    Lost,
    Back,
}

/// Tells once when the alerts of other drivers stop, because silence would mean a free road, and
/// once when they come again.
#[derive(Default)]
pub struct Reports {
    failing_since_ms: Option<u64>,
    is_told: bool,
}

impl Reports {
    pub fn answered(&mut self, now_ms: u64, status: &Status) {
        match status {
            Status::Reading => self.failing_since_ms = None,
            Status::Waiting { .. } => {
                self.failing_since_ms.get_or_insert(now_ms);
            }
            _ => {}
        }
    }

    /// Nobody rides, so nobody asks. A failure from before says nothing of the next ride.
    pub fn pause(&mut self) {
        *self = Self::default();
    }

    pub fn news(&mut self, now_ms: u64) -> Option<ReportsNews> {
        let is_lost = match self.failing_since_ms {
            Some(since_ms) => self.is_told || now_ms.saturating_sub(since_ms) > SILENT_MS,
            None => false,
        };
        if is_lost == self.is_told {
            return None;
        }
        self.is_told = is_lost;
        Some(if is_lost {
            ReportsNews::Lost
        } else {
            ReportsNews::Back
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Failure;

    #[test]
    fn tells_once_that_the_alerts_stopped_and_once_that_they_are_back() {
        let failing = Status::Waiting {
            until_ms: 0,
            reason: Failure::Refused,
        };
        let mut reports = Reports::default();
        let mut news = vec![];
        for minute in 0..60 {
            let status = match minute {
                5..40 => &failing,
                _ => &Status::Reading,
            };
            let now_ms = minute * 60_000;
            reports.answered(now_ms, status);
            news.extend(reports.news(now_ms).map(|news| (minute, news)));
        }
        assert_eq!(news, [(16, ReportsNews::Lost), (40, ReportsNews::Back)]);
    }
}

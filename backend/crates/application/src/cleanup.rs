//! The periodic removal of old records. When it happens is up to the server.

use std::sync::Arc;
use std::time::Duration;

use domain::policy::{CLEAN_UP_BATCH, CLEAN_UP_BATCHES};

use crate::ports::{CleanUp, MonotonicClock, OldRecords};

/// Used tokens first: a session has to wait for its own, and there can be thousands.
const ORDER: [OldRecords; 4] = [
    OldRecords::UsedRefreshTokens,
    OldRecords::ExpiredSessions,
    OldRecords::EmailCodes,
    OldRecords::WrongEmailCodes,
];

/// What one run did with one kind of records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanedUp {
    pub records: OldRecords,
    /// Without a batch whose outcome is unknown.
    pub removed: usize,
    /// One batch failed, and no other followed.
    pub has_failed: bool,
    /// Every batch of the run was full.
    pub may_be_left: bool,
}

/// What one run did, in the order in which it happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CleanUpReport {
    pub kinds: [CleanedUp; 4],
    pub duration: Duration,
}

pub struct CleanUpService {
    storage: Arc<dyn CleanUp>,
    clock: Arc<dyn MonotonicClock>,
}

impl CleanUpService {
    pub fn new(storage: Arc<dyn CleanUp>, clock: Arc<dyn MonotonicClock>) -> Self {
        Self { storage, clock }
    }

    /// One run. A failure ends only its kind, and nothing is repeated before the next run.
    pub async fn run(&self) -> CleanUpReport {
        let start = self.clock.elapsed();
        let mut kinds = ORDER.map(|records| CleanedUp {
            records,
            removed: 0,
            has_failed: false,
            may_be_left: false,
        });
        for kind in &mut kinds {
            self.clean_up(kind).await;
        }
        CleanUpReport {
            kinds,
            duration: self.clock.elapsed().saturating_sub(start),
        }
    }

    async fn clean_up(&self, kind: &mut CleanedUp) {
        for _ in 0..CLEAN_UP_BATCHES {
            let Ok(removed) = self.storage.remove_batch(kind.records).await else {
                kind.has_failed = true;
                return;
            };
            kind.removed += removed;
            if removed < CLEAN_UP_BATCH {
                return;
            }
        }
        kind.may_be_left = true;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::ports::CleanUpError;
    use crate::test_support::fakes::ManualClock;

    /// Old records by number only. Every call takes a second.
    #[derive(Default)]
    struct Script {
        old: Mutex<HashMap<OldRecords, usize>>,
        /// How many batches of a kind still succeed before one fails.
        failures: Mutex<HashMap<OldRecords, (usize, CleanUpError)>>,
        calls: Mutex<Vec<OldRecords>>,
        clock: Arc<ManualClock>,
    }

    impl Script {
        fn with(old: [usize; 4]) -> Arc<Self> {
            let script = Self::default();
            *script.old.lock().unwrap() = ORDER.into_iter().zip(old).collect();
            Arc::new(script)
        }

        fn fail(&self, records: OldRecords, after: usize, error: CleanUpError) {
            let mut failures = self.failures.lock().unwrap();
            failures.insert(records, (after, error));
        }

        async fn run(self: &Arc<Self>) -> CleanUpReport {
            let service = CleanUpService::new(self.clone(), self.clock.clone());
            service.run().await
        }

        /// How often each kind was asked for since the last time, in the order of the calls.
        fn calls(&self) -> Vec<(OldRecords, usize)> {
            let calls = std::mem::take(&mut *self.calls.lock().unwrap());
            let runs = calls.chunk_by(|a, b| a == b);
            runs.map(|run| (run[0], run.len())).collect()
        }
    }

    #[async_trait]
    impl CleanUp for Script {
        async fn remove_batch(&self, records: OldRecords) -> Result<usize, CleanUpError> {
            self.calls.lock().unwrap().push(records);
            self.clock.advance(Duration::from_secs(1));
            let mut failures = self.failures.lock().unwrap();
            match failures.get_mut(&records) {
                Some((0, error)) => {
                    let error = *error;
                    failures.remove(&records);
                    return Err(error);
                }
                Some((left, _)) => *left -= 1,
                None => {}
            }
            let mut old = self.old.lock().unwrap();
            let left = old.entry(records).or_default();
            let removed = (*left).min(CLEAN_UP_BATCH);
            *left -= removed;
            Ok(removed)
        }
    }

    const ERRORS: [CleanUpError; 2] = [CleanUpError::Unavailable, CleanUpError::OutcomeUnknown];

    fn done(records: OldRecords, removed: usize) -> CleanedUp {
        CleanedUp {
            records,
            removed,
            has_failed: false,
            may_be_left: false,
        }
    }

    /// Written out, so that a change of the order is noticed.
    #[tokio::test]
    async fn the_kinds_follow_each_other_in_the_approved_order() {
        let script = Script::with([1_200, 1, 700, 0]);
        let report = script.run().await;
        let expected = [
            (OldRecords::UsedRefreshTokens, 1_200, 3),
            (OldRecords::ExpiredSessions, 1, 1),
            (OldRecords::EmailCodes, 700, 2),
            (OldRecords::WrongEmailCodes, 0, 1),
        ];
        assert_eq!(
            script.calls(),
            expected.map(|(kind, _, calls)| (kind, calls))
        );
        assert_eq!(report.kinds, expected.map(|(kind, old, _)| done(kind, old)));
        // Seven calls of a second each.
        assert_eq!(report.duration, Duration::from_secs(7));
    }

    #[tokio::test]
    async fn a_batch_that_is_not_full_is_the_last() {
        for (old, calls) in [(0, 1), (499, 1), (500, 2), (501, 2), (1_000, 3)] {
            let script = Script::with([old; 4]);
            let report = script.run().await;
            assert_eq!(script.calls(), ORDER.map(|kind| (kind, calls)), "{old}");
            assert_eq!(report.kinds, ORDER.map(|kind| done(kind, old)), "{old}");
        }
    }

    #[tokio::test]
    async fn a_run_has_a_limit_and_the_next_one_goes_on() {
        for (place, kind) in ORDER.into_iter().enumerate() {
            let mut old = [1; 4];
            old[place] = 50_001;
            let script = Script::with(old);
            let report = script.run().await;
            let limited = |of: OldRecords| if of == kind { (of, 100) } else { (of, 1) };
            assert_eq!(script.calls(), ORDER.map(limited));
            let mut expected = ORDER.map(|kind| done(kind, 1));
            expected[place].removed = 50_000;
            expected[place].may_be_left = true;
            assert_eq!(report.kinds, expected);

            let mut expected = ORDER.map(|kind| done(kind, 0));
            expected[place].removed = 1;
            assert_eq!(script.run().await.kinds, expected);
        }
    }

    #[tokio::test]
    async fn a_failure_ends_only_its_kind_until_the_next_run() {
        for error in ERRORS {
            for (place, kind) in ORDER.into_iter().enumerate() {
                let script = Script::with([1_700; 4]);
                script.fail(kind, 2, error);
                let report = script.run().await;
                // Two that succeeded, and the one that failed.
                let calls = |of: OldRecords| if of == kind { (of, 3) } else { (of, 4) };
                assert_eq!(script.calls(), ORDER.map(calls), "{kind:?}: {error}");
                let mut expected = ORDER.map(|kind| done(kind, 1_700));
                expected[place].removed = 1_000;
                expected[place].has_failed = true;
                assert_eq!(report.kinds, expected, "{kind:?}: {error}");

                // From the first kind on, and with what is old then.
                let report = script.run().await;
                let calls = |of: OldRecords| if of == kind { (of, 2) } else { (of, 1) };
                assert_eq!(script.calls(), ORDER.map(calls));
                let mut expected = ORDER.map(|kind| done(kind, 0));
                expected[place].removed = 700;
                assert_eq!(report.kinds, expected);
            }
        }
    }

    #[tokio::test]
    async fn without_a_storage_each_kind_is_tried_once() {
        let script = Script::with([1; 4]);
        for kind in ORDER {
            script.fail(kind, 0, CleanUpError::Unavailable);
        }
        let report = script.run().await;
        assert_eq!(script.calls(), ORDER.map(|kind| (kind, 1)));
        assert!(report.kinds.iter().all(|k| k.has_failed && k.removed == 0));
    }
}

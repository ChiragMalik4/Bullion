use std::time::Instant;

use application::ports::{Clock, MonotonicClock, Pause};
use async_trait::async_trait;
use time::{Duration, OffsetDateTime};

/// The clock of the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "this adapter is the only reader of the system clock"
    )]
    fn now(&self) -> OffsetDateTime {
        whole_microseconds(OffsetDateTime::now_utc())
    }
}

/// The time since this value was made, from a clock that no correction can change.
#[derive(Debug, Clone, Copy)]
pub struct SystemMonotonicClock(Instant);

impl SystemMonotonicClock {
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

impl MonotonicClock for SystemMonotonicClock {
    fn elapsed(&self) -> std::time::Duration {
        self.0.elapsed()
    }
}

/// Waits without occupying a thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioPause;

#[async_trait]
impl Pause for TokioPause {
    async fn wait(&self, time: std::time::Duration) {
        tokio::time::sleep(time).await;
    }
}

/// Drops what PostgreSQL would drop.
fn whole_microseconds(time: OffsetDateTime) -> OffsetDateTime {
    time - Duration::nanoseconds(i64::from(time.nanosecond() % 1_000))
}

#[cfg(test)]
mod tests {
    use time::UtcOffset;

    use super::*;

    #[test]
    fn the_time_is_current_and_in_utc() {
        let now = SystemClock.now();
        assert_eq!(now.offset(), UtcOffset::UTC);
        let written = OffsetDateTime::from_unix_timestamp(1_796_083_200).unwrap();
        assert!(
            now > written,
            "earlier than 2026-12-01, when this test was written"
        );
    }

    #[test]
    fn the_monotonic_clock_only_moves_forward() {
        let clock = SystemMonotonicClock::start();
        let times: Vec<_> = (0..10_000).map(|_| clock.elapsed()).collect();
        assert!(times.is_sorted());
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(clock.elapsed() >= times[0] + std::time::Duration::from_millis(5));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_lasts_as_long_as_asked() {
        let start = tokio::time::Instant::now();
        TokioPause.wait(std::time::Duration::from_secs(4)).await;
        assert_eq!(start.elapsed().as_secs(), 4);
    }

    #[test]
    fn the_time_has_whole_microseconds() {
        let second = OffsetDateTime::UNIX_EPOCH;
        for (nanoseconds, expected) in [(0, 0), (999, 0), (1_000, 1_000), (1_999_999, 1_999_000)] {
            let time = whole_microseconds(second + Duration::nanoseconds(nanoseconds));
            assert_eq!(time, second + Duration::nanoseconds(expected));
        }
        assert_eq!(SystemClock.now().nanosecond() % 1_000, 0);
    }
}

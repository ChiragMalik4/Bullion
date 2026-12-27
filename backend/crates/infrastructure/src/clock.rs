use application::ports::Clock;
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
    fn the_time_has_whole_microseconds() {
        let second = OffsetDateTime::UNIX_EPOCH;
        for (nanoseconds, expected) in [(0, 0), (999, 0), (1_000, 1_000), (1_999_999, 1_999_000)] {
            let time = whole_microseconds(second + Duration::nanoseconds(nanoseconds));
            assert_eq!(time, second + Duration::nanoseconds(expected));
        }
        assert_eq!(SystemClock.now().nanosecond() % 1_000, 0);
    }
}

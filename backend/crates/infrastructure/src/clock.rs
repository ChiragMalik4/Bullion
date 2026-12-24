use application::ports::Clock;
use time::OffsetDateTime;

/// The clock of the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "this adapter is the only reader of the system clock"
    )]
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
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
}

use std::time::Duration;

use async_trait::async_trait;
use time::OffsetDateTime;

/// The only source of the current time.
pub trait Clock: Send + Sync {
    /// Always in UTC and in whole microseconds, which is all that PostgreSQL stores: a
    /// record is then equal to its stored copy. May step backwards when the system clock is
    /// corrected.
    fn now(&self) -> OffsetDateTime;
}

/// Measures how much time has passed. Unlike [`Clock`], it never steps backwards or jumps when
/// the system clock is corrected, so limits use it. Says nothing about the date.
pub trait MonotonicClock: Send + Sync {
    /// Since some fixed moment before the first call.
    fn elapsed(&self) -> Duration;
}

/// Waits, without holding anything that others need.
#[async_trait]
pub trait Pause: Send + Sync {
    async fn wait(&self, time: Duration);
}

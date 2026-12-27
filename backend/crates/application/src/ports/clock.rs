use time::OffsetDateTime;

/// The only source of the current time.
pub trait Clock: Send + Sync {
    /// Always in UTC and in whole microseconds, which is all that PostgreSQL stores: a
    /// record is then equal to its stored copy. May step backwards when the system clock is
    /// corrected.
    fn now(&self) -> OffsetDateTime;
}

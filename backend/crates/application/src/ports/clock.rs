use time::OffsetDateTime;

/// The only source of the current time.
pub trait Clock: Send + Sync {
    /// Always in UTC. May step backwards when the system clock is corrected.
    fn now(&self) -> OffsetDateTime;
}

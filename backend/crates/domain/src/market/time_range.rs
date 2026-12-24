use time::OffsetDateTime;

use crate::DomainError;

/// A period that includes its start and excludes its end. Never empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    from: OffsetDateTime,
    to: OffsetDateTime,
}

impl TimeRange {
    pub fn new(from: OffsetDateTime, to: OffsetDateTime) -> Result<Self, DomainError> {
        if from >= to {
            return Err(DomainError::EmptyTimeRange);
        }
        Ok(Self { from, to })
    }

    pub const fn from(&self) -> OffsetDateTime {
        self.from
    }

    pub const fn to(&self) -> OffsetDateTime {
        self.to
    }

    pub fn contains(&self, at: OffsetDateTime) -> bool {
        self.from <= at && at < self.to
    }
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::*;

    #[test]
    fn excludes_its_end_and_is_never_empty() {
        let start = OffsetDateTime::UNIX_EPOCH;
        let end = start + Duration::HOUR;
        assert_eq!(
            TimeRange::new(start, start),
            Err(DomainError::EmptyTimeRange)
        );
        assert_eq!(TimeRange::new(end, start), Err(DomainError::EmptyTimeRange));
        let range = TimeRange::new(start, end).unwrap();
        assert!(range.contains(start));
        assert!(!range.contains(end));
        assert!(!range.contains(start - Duration::NANOSECOND));
    }
}

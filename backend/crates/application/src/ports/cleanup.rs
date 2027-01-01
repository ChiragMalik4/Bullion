use async_trait::async_trait;
use thiserror::Error;

use super::CommitError;

/// What the periodic clean-up removes. How long each is kept is in `domain::policy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OldRecords {
    UsedRefreshTokens,
    /// With their last token, and only once their used tokens are gone.
    ExpiredSessions,
    EmailCodes,
    WrongEmailCodes,
}

/// One batch gave no result. The next run asks again which records are old, so it needs to
/// know nothing about this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CleanUpError {
    /// Nothing of this batch was removed.
    #[error("the storage is unavailable")]
    Unavailable,
    /// All or nothing of this batch was removed.
    #[error("it is not known whether the batch was removed")]
    OutcomeUnknown,
}

impl From<CommitError> for CleanUpError {
    fn from(error: CommitError) -> Self {
        match error {
            CommitError::RolledBack => Self::Unavailable,
            CommitError::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

/// Removes old records and nothing else. The storage alone decides, with its own clock, what is
/// old: the caller can pass neither a time nor an age nor a number.
#[async_trait]
pub trait CleanUp: Send + Sync {
    /// Removes the oldest records of this kind, at most `CLEAN_UP_BATCH`, and returns how many
    /// there were. Fewer mean that nothing else can be removed now. Never waits for a record
    /// that somebody else has locked, but leaves it.
    ///
    /// One complete transaction. Never repeated, whatever the result.
    async fn remove_batch(&self, records: OldRecords) -> Result<usize, CleanUpError>;
}

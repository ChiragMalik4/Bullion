use async_trait::async_trait;
use domain::{AuditEntryId, PasswordHash, SessionId, UserId};
use thiserror::Error;
use time::OffsetDateTime;

use super::CommitError;

/// Whom to delete, and what must still be true at that moment.
#[derive(Debug, Clone, Copy)]
pub struct DeletionOrder<'a> {
    pub user_id: UserId,
    /// Of the caller. It must belong to the user and be live.
    pub session_id: SessionId,
    /// The hash that the entered password was compared with.
    pub compared: &'a PasswordHash,
    /// For the entry that remains without a user.
    pub entry_id: AuditEntryId,
    pub now: OffsetDateTime,
}

/// What came of a deletion. Only `Deleted` changed something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "nothing is deleted unless it says so"]
pub enum Deletion {
    Deleted,
    UnknownUser,
    PasswordChanged,
    /// The session has ended or expired, or is not one of this user.
    SessionNotLive,
}

/// A deletion gave no result. The three cases need different handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UserDeletionError {
    /// Not possible at the moment, for example because somebody else kept a lock for too long.
    /// Nothing was deleted.
    #[error("the storage is unavailable")]
    Unavailable,
    /// A defect: what is stored does not fit the deletion, as with a user without an account.
    /// Nothing was deleted, and trying again does not help.
    #[error("the stored data does not fit the deletion")]
    Inconsistent,
    /// Everything or nothing was deleted. Never repeat it automatically.
    #[error("it is not known whether the user was deleted")]
    OutcomeUnknown,
}

impl From<CommitError> for UserDeletionError {
    fn from(error: CommitError) -> Self {
        match error {
            CommitError::RolledBack => Self::Unavailable,
            CommitError::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

/// Deletes users. Offers nothing else: it reads nothing for the caller, and cannot change a
/// user, a session or an account. Only the service of the deletion may receive it (ADR-0008).
///
/// The **checks** decide the answer. The first one that fails is reported, whatever else is
/// wrong: the user exists (`UnknownUser`), has an account (`Inconsistent`), has the compared
/// hash (`PasswordChanged`), and the session is live (`SessionNotLive`). Last of all, an entry
/// ID that is in use is `Inconsistent`.
///
/// The **locks** protect the checks, in an order of their own: the account, then the user, then
/// every session of the user by ID. The first three checks come between the user and the
/// sessions, and the fourth after the sessions. So whoever keeps a session locked delays only an
/// answer that depends on sessions, while a locked account or user delays every answer about
/// that user. A lock that does not become free in time is `Unavailable`.
#[async_trait]
pub trait UserDeletion: Send + Sync {
    /// Deletes the user with everything that belongs to them, or stores nothing. Entries of the
    /// audit log stay without the user, their sessions and requests, and one is added.
    ///
    /// One complete transaction. Never repeated, whatever the result.
    async fn delete(&self, order: &DeletionOrder<'_>) -> Result<Deletion, UserDeletionError>;
}

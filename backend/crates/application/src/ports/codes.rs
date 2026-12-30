//! Codes sent by email, and what a right one changes (ADR-0008, ADR-0010).
//!
//! Every transaction locks its user first, so of several requests for one user, each sees what
//! the one before has stored. It reads the codes and attempts only after the lock. It names no
//! user in its operations and reaches no account.

use async_trait::async_trait;
use domain::{
    AuditEntryId, CodeHash, CodeHistory, EmailAddress, EmailCodeId, PasswordHash, UserId,
    WrongCodeId,
};
use time::OffsetDateTime;

use super::{CommitError, RepositoryError, UnitOfWorkError};
use crate::UserProfile;

/// A code that will be sent. Also the record of its email, which counts for the limits.
#[derive(Debug, Clone, Copy)]
pub struct NewCode {
    pub id: EmailCodeId,
    pub hash: CodeHash,
    pub created_at: OffsetDateTime,
}

/// An attempt that was compared and is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrongCode {
    pub id: WrongCodeId,
    pub attempted_at: OffsetDateTime,
}

/// The audit entry of a code that was right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeRecord {
    pub id: AuditEntryId,
    pub request_id: String,
    /// Also when the change took effect.
    pub created_at: OffsetDateTime,
}

/// The codes of a user as they were right after the lock.
#[derive(Debug, Clone, Default)]
pub struct CodeState {
    /// For the purpose of the transaction.
    pub history: CodeHistory,
    /// When the latest emails were sent, for whatever purpose: the limit belongs to the address.
    pub emails: Vec<OffsetDateTime>,
}

/// Only `EmailVerificationService` may receive it.
#[async_trait]
pub trait VerificationStore: Send + Sync {
    /// Waits for the user, locks them, and only then reads their codes. `None` if there is no
    /// such user.
    async fn lock_for_verification(
        &self,
        user_id: UserId,
    ) -> Result<Option<Box<dyn VerificationUnitOfWork>>, RepositoryError>;
}

/// One locked user and their codes for the verification of the address. Cannot change a
/// password, end a session or touch a code for a reset. Dropping it stores nothing.
#[async_trait]
pub trait VerificationUnitOfWork: Send {
    fn user(&self) -> &UserProfile;

    fn codes(&self) -> &CodeState;

    /// Ends the active code, if there is one, and stores the new one. Does not touch the wrong
    /// attempts.
    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError>;

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError>;

    /// Uses up the active code and marks the address as verified, with one audit entry. Refused
    /// with `NotWritable` without an active code or if the address is verified already.
    async fn confirm_address(&mut self, record: &CodeRecord) -> Result<(), RepositoryError>;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

/// Only `PasswordResetService` may receive it.
#[async_trait]
pub trait ResetStore: Send + Sync {
    /// Finds the user of an address, in whatever case it is written, waits for them, locks them,
    /// and only then reads their codes. `None` if there is no such user, which takes a
    /// transaction as well.
    async fn lock_for_reset(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Box<dyn ResetUnitOfWork>>, RepositoryError>;
}

/// One locked user and their codes for a new password. Cannot verify an address or touch a code
/// for that. Dropping it stores nothing.
#[async_trait]
pub trait ResetUnitOfWork: Send {
    fn user_id(&self) -> UserId;

    /// As it was entered at the registration.
    fn address(&self) -> &EmailAddress;

    fn codes(&self) -> &CodeState;

    /// Ends the active code, if there is one, and stores the new one. Does not touch the wrong
    /// attempts.
    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError>;

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError>;

    /// Uses up the active code, stores the new hash and ends **every** session of the user that
    /// has not ended, with one audit entry for all of it. One operation, so that nobody can do
    /// one part without the others. Refused with `NotWritable` without an active code.
    async fn replace_password(
        &mut self,
        hash: &PasswordHash,
        record: &CodeRecord,
    ) -> Result<(), RepositoryError>;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

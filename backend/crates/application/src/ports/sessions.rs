use async_trait::async_trait;
use domain::{
    AuditEntryId, DeviceLabel, EmailAddress, PasswordHash, RefreshState, RefreshTokenHash,
    RefreshTokenId, SessionId, SessionPosition, UserId,
};
use time::OffsetDateTime;

use super::{CommitError, NewSession, RepositoryError, SessionStoreError, UnitOfWorkError};
use crate::UserProfile;

/// A user together with the hash that a password has to be compared with.
#[derive(Debug, Clone)]
pub struct Credentials {
    pub user: UserProfile,
    pub password_hash: PasswordHash,
}

/// Finds a password hash for a login. Only `LoginService` may receive it.
#[async_trait]
pub trait CredentialReader: Send + Sync {
    /// Finds the user of an address, in whatever case it is written.
    async fn find_credentials(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Credentials>, RepositoryError>;
}

/// Finds the password hash of the user who sends the request, and of nobody by their address.
/// Only `UserDeletionService` may receive it, and gives it only the ID of a verified token.
#[async_trait]
pub trait OwnCredentialReader: Send + Sync {
    async fn find_own(&self, user_id: UserId) -> Result<Option<Credentials>, RepositoryError>;
}

/// The audit entry of a session that ends before it expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: AuditEntryId,
    pub request_id: String,
    /// Also when the session ended.
    pub created_at: OffsetDateTime,
}

/// Which session of a user to end, and on whose behalf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionToEnd {
    /// The caller signs out. Whether the session is still live does not matter.
    Own(SessionId),
    /// The caller ends one of their sessions, and may do so only while their own is live.
    Chosen {
        caller: SessionId,
        target: SessionId,
    },
}

/// What came of ending a session. Only `Ended` stored something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnding {
    Ended,
    HadEnded,
    /// The user has no such session, though somebody else may.
    Unknown,
    /// The session of the caller has ended or expired.
    CallerNotLive,
}

/// What came of starting a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "nothing is stored if the password has changed"]
pub enum SessionStart {
    Started,
    /// The user has another password by now, or no longer exists. Nothing was stored.
    PasswordChanged,
}

/// Stores sessions, each change in one transaction that is complete when the call returns.
/// Nothing is ever repeated. Reaches no account, portfolio or ledger (ADR-0008).
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Stores a session with its first refresh token, if the password hash of the user is still
    /// the one that was `compared`. Waits for a transaction that has locked the user and then
    /// looks at what it stored, and keeps the hash from changing until the session is stored. So
    /// no session from an old password outlives a reset (M6-2).
    async fn start(
        &self,
        user_id: UserId,
        compared: &PasswordHash,
        session: &NewSession,
    ) -> Result<SessionStart, SessionStoreError>;

    /// Ends a session of this user with one audit entry, or stores nothing. If two sessions
    /// are involved, they are locked in the order of their IDs, so that two devices can end
    /// each other without a deadlock.
    async fn end(
        &self,
        user_id: UserId,
        session: SessionToEnd,
        record: &SessionRecord,
    ) -> Result<SessionEnding, SessionStoreError>;

    /// Finds the session of a refresh token, waits for it, locks it, and only then reads both
    /// again. `None` if nobody ever had this token.
    async fn lock_by_token(
        &self,
        token: &RefreshTokenHash,
    ) -> Result<Option<Box<dyn RefreshUnitOfWork>>, RepositoryError>;
}

/// What a refresh stores: the next token, and how long the session lasts now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rotation {
    pub token_id: RefreshTokenId,
    pub token_hash: RefreshTokenHash,
    /// When the old token was used and the new one issued.
    pub issued_at: OffsetDateTime,
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// One locked session with the refresh token that was presented. Its operations name neither,
/// so they cannot reach any other. Dropping it stores nothing.
#[async_trait]
pub trait RefreshUnitOfWork: Send {
    fn user_id(&self) -> UserId;

    fn session_id(&self) -> SessionId;

    /// As it was right after the lock.
    fn state(&self) -> RefreshState;

    /// Marks the presented token as used and stores the next one. Refused with
    /// `NotWritable` if the token is used already or the session has ended.
    async fn rotate(&mut self, rotation: &Rotation) -> Result<(), RepositoryError>;

    /// Ends the session because its token arrived again, with one audit entry. Refused with
    /// `NotWritable` if it has ended already.
    async fn end_for_reuse(&mut self, record: &SessionRecord) -> Result<(), RepositoryError>;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

/// A session as its user sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub id: SessionId,
    pub device_label: Option<DeviceLabel>,
    pub created_at: OffsetDateTime,
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
}

/// A part of the list of one user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionQuery {
    pub user_id: UserId,
    /// The session that asks.
    pub caller: SessionId,
    pub now: OffsetDateTime,
    /// Only sessions behind this position, which may have ended meanwhile.
    pub after: Option<SessionPosition>,
    pub limit: u16,
}

/// Plain reads about sessions.
#[async_trait]
pub trait SessionReader: Send + Sync {
    /// The live sessions of the user, newest first. `None` if the session of the caller is
    /// not one of them.
    async fn live_sessions(
        &self,
        query: &SessionQuery,
    ) -> Result<Option<Vec<LiveSession>>, RepositoryError>;
}

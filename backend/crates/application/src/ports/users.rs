use async_trait::async_trait;
use domain::{
    AuditEntryId, DeviceLabel, EmailAddress, PasswordHash, RefreshTokenHash, RefreshTokenId,
    SessionId, UserId, UserName, WatchlistId,
};
use time::OffsetDateTime;

use super::{NewCode, RepositoryError};
use crate::UserProfile;

/// A user to be created.
#[derive(Debug, Clone)]
pub struct NewUser {
    pub id: UserId,
    pub email: EmailAddress,
    pub password_hash: PasswordHash,
    pub name: Option<UserName>,
    /// When the user declared to be 18 or older (OQ-044).
    pub adult_declared_at: OffsetDateTime,
    /// Which notice the user accepted (P3-D10).
    pub notice_version: &'static str,
    pub notice_accepted_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

/// The first watchlist of a new user, which is the default one (OQ-019).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewWatchlist {
    pub id: WatchlistId,
    pub name: &'static str,
    pub created_at: OffsetDateTime,
}

/// A session with its first refresh token, which is stored as a hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    pub id: SessionId,
    pub device_label: Option<DeviceLabel>,
    pub created_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    pub refresh_token_id: RefreshTokenId,
    pub refresh_token_hash: RefreshTokenHash,
}

/// The audit entry of a registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistrationRecord {
    pub id: AuditEntryId,
    pub request_id: String,
    pub created_at: OffsetDateTime,
}

/// Part of a registration: stores the user first.
#[async_trait]
pub trait NewUserStore: Send {
    /// Stores the user and gives access to their other records, which cannot exist before.
    /// An email address that is in use, in whatever case, is a `Duplicate`.
    async fn insert_user(
        &mut self,
        user: &NewUser,
    ) -> Result<&mut dyn NewUserRecords, RepositoryError>;
}

/// The records of the user that this transaction has just stored. They need no user ID, so
/// they cannot be given to anybody else.
#[async_trait]
pub trait NewUserRecords: Send {
    async fn insert_watchlist(&mut self, watchlist: &NewWatchlist) -> Result<(), RepositoryError>;

    async fn insert_session(&mut self, session: &NewSession) -> Result<(), RepositoryError>;

    /// The first code for the verification of the address. Without a way to send it, a
    /// registration stores none.
    async fn insert_code(&mut self, code: &NewCode) -> Result<(), RepositoryError>;

    async fn record_registration(
        &mut self,
        record: &RegistrationRecord,
    ) -> Result<(), RepositoryError>;
}

/// Plain reads about users. Never returns a password hash.
#[async_trait]
pub trait UserReader: Send + Sync {
    async fn find_profile(&self, id: UserId) -> Result<Option<UserProfile>, RepositoryError>;
}

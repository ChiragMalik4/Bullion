//! Users and what a registration creates with them (P3-D4).

use application::UserProfile;
use application::ports::{
    CredentialReader, Credentials, NewSession, NewUser, NewWatchlist, OwnCredentialReader,
    RegistrationRecord, RepositoryError, UserReader,
};
use async_trait::async_trait;
use domain::{DeviceLabel, DomainError, EmailAddress, PasswordHash, UserId, UserName};
use sqlx::PgConnection;
use time::OffsetDateTime;

use super::super::Database;
use super::super::reading::{READ_LIMIT, Reads};
use super::error::Failure;

pub(super) async fn insert_user(
    connection: &mut PgConnection,
    user: &NewUser,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO users (id, email, password_hash, display_name, adult_declared_at,
                            notice_version, notice_accepted_at, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        user.id.as_uuid(),
        user.email.original(),
        user.password_hash.reveal(),
        user.name.as_ref().map(UserName::as_str),
        user.adult_declared_at,
        user.notice_version,
        user.notice_accepted_at,
        user.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn insert_watchlist(
    connection: &mut PgConnection,
    user_id: UserId,
    watchlist: &NewWatchlist,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO watchlists (id, user_id, name, position, is_default, created_at)
         VALUES ($1, $2, $3, 0, true, $4)",
        watchlist.id.as_uuid(),
        user_id.as_uuid(),
        watchlist.name,
        watchlist.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn insert_session(
    connection: &mut PgConnection,
    user_id: UserId,
    session: &NewSession,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO auth_sessions (id, user_id, device_label, created_at, last_used_at, expires_at)
         VALUES ($1, $2, $3, $4, $4, $5)",
        session.id.as_uuid(),
        user_id.as_uuid(),
        session.device_label.as_ref().map(DeviceLabel::as_str),
        session.created_at,
        session.expires_at
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!(
        "INSERT INTO refresh_tokens (id, session_id, token_hash, issued_at)
         VALUES ($1, $2, $3, $4)",
        session.refresh_token_id.as_uuid(),
        session.id.as_uuid(),
        session.refresh_token_hash.as_bytes(),
        session.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn insert_audit_entry(
    connection: &mut PgConnection,
    user_id: UserId,
    record: &RegistrationRecord,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO audit_log (id, actor_user_id, action, request_id, created_at)
         VALUES ($1, $2, 'USER_REGISTERED', $3, $4)",
        record.id.as_uuid(),
        user_id.as_uuid(),
        record.request_id,
        record.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Reads users without a transaction.
#[derive(Clone)]
pub struct PostgresUsers(Reads);

impl Database {
    pub fn users(&self) -> PostgresUsers {
        PostgresUsers(self.reads.clone())
    }
}

async fn read_row(
    connection: &mut PgConnection,
    id: UserId,
) -> Result<Option<ProfileRow>, sqlx::Error> {
    sqlx::query_as!(
        ProfileRow,
        r#"SELECT email, email_verified_at IS NOT NULL AS "is_email_verified!",
                  display_name, created_at
           FROM users WHERE id = $1"#,
        id.as_uuid()
    )
    .fetch_optional(connection)
    .await
}

/// Within a transaction.
pub(super) async fn read_profile(
    connection: &mut PgConnection,
    id: UserId,
) -> Result<Option<UserProfile>, Failure> {
    let row = read_row(connection, id).await?;
    Ok(row.map(|row| row.profile(id)).transpose()?)
}

#[async_trait]
impl UserReader for PostgresUsers {
    async fn find_profile(&self, id: UserId) -> Result<Option<UserProfile>, RepositoryError> {
        let read = async |connection: &mut PgConnection| read_row(connection, id).await;
        let row = self.0.read(READ_LIMIT, read).await;
        let row = row.map_err(|error| Failure::from(error).explain("read a user"))?;
        let profile = row.map(|row| row.profile(id));
        profile.transpose().map_err(RepositoryError::InvalidRecord)
    }
}

struct ProfileRow {
    email: String,
    is_email_verified: bool,
    display_name: Option<String>,
    created_at: OffsetDateTime,
}

impl ProfileRow {
    fn profile(self, id: UserId) -> Result<UserProfile, DomainError> {
        let name = self.display_name.as_deref().map(UserName::parse);
        Ok(UserProfile {
            id,
            email: EmailAddress::parse(&self.email)?,
            is_email_verified: self.is_email_verified,
            name: name.transpose()?,
            created_at: self.created_at,
        })
    }
}

/// Reads password hashes for the login. Apart from [`PostgresUsers`], so that nothing else
/// gets them by accident.
#[derive(Clone)]
pub struct PostgresCredentials(Reads);

impl Database {
    pub fn credentials(&self) -> PostgresCredentials {
        PostgresCredentials(self.reads.clone())
    }
}

#[async_trait]
impl CredentialReader for PostgresCredentials {
    async fn find_credentials(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Credentials>, RepositoryError> {
        let read = async |connection: &mut PgConnection| {
            // The index of the unique address needs exactly this expression.
            sqlx::query!(
                r#"SELECT id, email, email_verified_at IS NOT NULL AS "is_email_verified!",
                          display_name, created_at, password_hash
                   FROM users WHERE lower(email COLLATE "C") = $1"#,
                email.canonical()
            )
            .fetch_optional(connection)
            .await
        };
        let row = self.0.read(READ_LIMIT, read).await;
        let row = row.map_err(|error| Failure::from(error).explain("read the user of a login"))?;
        let credentials = row.map(|row| {
            let user = ProfileRow {
                email: row.email,
                is_email_verified: row.is_email_verified,
                display_name: row.display_name,
                created_at: row.created_at,
            };
            Ok(Credentials {
                user: user.profile(UserId::from_uuid(row.id))?,
                password_hash: PasswordHash::from_stored(row.password_hash),
            })
        });
        let credentials: Result<_, DomainError> = credentials.transpose();
        credentials.map_err(RepositoryError::InvalidRecord)
    }
}

/// Reads the password hash of one user by their ID, for the deletion. Apart from
/// [`PostgresCredentials`], so that nobody can look for an address with it.
#[derive(Clone)]
pub struct PostgresOwnCredentials(Reads);

impl Database {
    pub fn own_credentials(&self) -> PostgresOwnCredentials {
        PostgresOwnCredentials(self.reads.clone())
    }
}

#[async_trait]
impl OwnCredentialReader for PostgresOwnCredentials {
    async fn find_own(&self, user_id: UserId) -> Result<Option<Credentials>, RepositoryError> {
        let read = async |connection: &mut PgConnection| {
            sqlx::query!(
                r#"SELECT email, email_verified_at IS NOT NULL AS "is_email_verified!",
                          display_name, created_at, password_hash
                   FROM users WHERE id = $1"#,
                user_id.as_uuid()
            )
            .fetch_optional(connection)
            .await
        };
        let row = self.0.read(READ_LIMIT, read).await;
        let row =
            row.map_err(|error| Failure::from(error).explain("read the user of a deletion"))?;
        let credentials = row.map(|row| {
            let user = ProfileRow {
                email: row.email,
                is_email_verified: row.is_email_verified,
                display_name: row.display_name,
                created_at: row.created_at,
            };
            Ok(Credentials {
                user: user.profile(user_id)?,
                password_hash: PasswordHash::from_stored(row.password_hash),
            })
        });
        let credentials: Result<_, DomainError> = credentials.transpose();
        credentials.map_err(RepositoryError::InvalidRecord)
    }
}

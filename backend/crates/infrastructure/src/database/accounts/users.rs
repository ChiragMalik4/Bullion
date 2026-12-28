//! Users and what a registration creates with them (P3-D4).

use application::UserProfile;
use application::ports::{
    NewSession, NewUser, NewWatchlist, RegistrationRecord, RepositoryError, UserReader,
};
use async_trait::async_trait;
use domain::{EmailAddress, UserId, UserName};
use sqlx::PgConnection;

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
        "INSERT INTO auth_sessions (id, user_id, created_at, expires_at) VALUES ($1, $2, $3, $4)",
        session.id.as_uuid(),
        user_id.as_uuid(),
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

#[async_trait]
impl UserReader for PostgresUsers {
    async fn find_profile(&self, id: UserId) -> Result<Option<UserProfile>, RepositoryError> {
        let read = async |connection: &mut PgConnection| {
            sqlx::query!(
                r#"SELECT email, email_verified_at IS NOT NULL AS "is_email_verified!",
                          display_name, created_at
                   FROM users WHERE id = $1"#,
                id.as_uuid()
            )
            .fetch_optional(connection)
            .await
        };
        let row = self.0.read(READ_LIMIT, read).await;
        let row = row.map_err(|error| Failure::from(error).explain("read a user"))?;
        let Some(row) = row else {
            return Ok(None);
        };
        let profile = || {
            let name = row.display_name.as_deref().map(UserName::parse);
            Ok(UserProfile {
                id,
                email: EmailAddress::parse(&row.email)?,
                is_email_verified: row.is_email_verified,
                name: name.transpose()?,
                created_at: row.created_at,
            })
        };
        profile().map(Some).map_err(RepositoryError::InvalidRecord)
    }
}

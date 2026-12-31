//! The deletion of a user, by the function of migration 0007 (ADR-0007, ADR-0008).
//!
//! The server has no right to delete a row. The function locks, checks and deletes; this
//! adapter limits its time, decides whether to commit, and translates the answer.

use application::ports::{Deletion, DeletionOrder, UserDeletion, UserDeletionError};
use async_trait::async_trait;
use sqlx::{PgConnection, PgPool};
use tracing::error;

use super::super::Database;
use super::AccountLimits;
use super::error::{Failure, code, log};
use super::session::Session;

const NAME: &str = "delete a user";

/// Deletes users. Can do nothing else.
#[derive(Clone)]
pub struct PostgresDeletion {
    transactions: PgPool,
    limits: AccountLimits,
}

impl Database {
    pub fn user_deletion(&self, limits: AccountLimits) -> PostgresDeletion {
        PostgresDeletion {
            transactions: self.transactions.clone(),
            limits,
        }
    }
}

/// Whether trying again would not help: an exception of the function, a broken rule, such as a
/// table that the function does not know, or a value that does not fit.
fn is_defect(error: &sqlx::Error) -> bool {
    let code = code(error).unwrap_or_default();
    code == "P0001" || code.starts_with("22") || code.starts_with("23")
}

/// `None` is a defect. It is logged here, because nobody after this knows the reason.
async fn call(
    connection: &mut PgConnection,
    order: &DeletionOrder<'_>,
) -> Result<Option<Deletion>, Failure> {
    let answer = sqlx::query_scalar!(
        "SELECT delete_user($1, $2, $3, $4, $5)",
        order.user_id.as_uuid(),
        order.session_id.as_uuid(),
        order.compared.reveal(),
        order.entry_id.as_uuid(),
        order.now
    )
    .fetch_one(connection)
    .await;
    match answer {
        Ok(answer) => Ok(understood(answer.as_deref())),
        Err(error) if is_defect(&error) => {
            log(NAME, error);
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

fn understood(answer: Option<&str>) -> Option<Deletion> {
    match answer {
        Some("DELETED") => Some(Deletion::Deleted),
        Some("UNKNOWN_USER") => Some(Deletion::UnknownUser),
        Some("PASSWORD_CHANGED") => Some(Deletion::PasswordChanged),
        Some("SESSION_NOT_LIVE") => Some(Deletion::SessionNotLive),
        _ => {
            error!(operation = NAME, "the function gave an unknown answer");
            None
        }
    }
}

#[async_trait]
impl UserDeletion for PostgresDeletion {
    async fn delete(&self, order: &DeletionOrder<'_>) -> Result<Deletion, UserDeletionError> {
        let session = Session::begin(&self.transactions, self.limits).await;
        let mut session = session.map_err(|_| UserDeletionError::Unavailable)?;
        let answer = session
            .run(NAME, async |connection| call(connection, order).await)
            .await;
        if answer == Ok(Some(Deletion::Deleted)) {
            session.commit().await?;
            return Ok(Deletion::Deleted);
        }
        // Frees the locks. If this fails, PostgreSQL rolls back in any case.
        let _ = session.rollback().await;
        match answer {
            Ok(Some(refused)) => Ok(refused),
            Ok(None) => Err(UserDeletionError::Inconsistent),
            // Every defect has been noticed before.
            Err(_) => Err(UserDeletionError::Unavailable),
        }
    }
}

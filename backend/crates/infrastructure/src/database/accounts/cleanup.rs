//! The removal of old records, by the functions of migration 0007 (ADR-0006).
//!
//! The server has no right to delete a row. The functions decide with the clock of PostgreSQL
//! what is old, and how much one call removes; this adapter can tell them neither.

use application::ports::{CleanUp, CleanUpError, OldRecords, RepositoryError};
use async_trait::async_trait;
use sqlx::{PgConnection, PgPool};
use tracing::error;

use super::super::Database;
use super::AccountLimits;
use super::error::{Failure, log};
use super::session::Session;

/// Removes old records. Can do nothing else.
#[derive(Clone)]
pub struct PostgresCleanUp {
    transactions: PgPool,
    limits: AccountLimits,
}

impl Database {
    pub fn clean_up(&self, limits: AccountLimits) -> PostgresCleanUp {
        PostgresCleanUp {
            transactions: self.transactions.clone(),
            limits,
        }
    }
}

const fn name(records: OldRecords) -> &'static str {
    match records {
        OldRecords::UsedRefreshTokens => "remove used refresh tokens",
        OldRecords::ExpiredSessions => "remove expired sessions",
        OldRecords::EmailCodes => "remove old email codes",
        OldRecords::WrongEmailCodes => "remove old wrong attempts",
    }
}

async fn call(
    connection: &mut PgConnection,
    records: OldRecords,
) -> Result<Option<i64>, sqlx::Error> {
    match records {
        OldRecords::UsedRefreshTokens => {
            sqlx::query_scalar!("SELECT clean_up_refresh_tokens()")
                .fetch_one(connection)
                .await
        }
        OldRecords::ExpiredSessions => {
            sqlx::query_scalar!("SELECT clean_up_sessions()")
                .fetch_one(connection)
                .await
        }
        OldRecords::EmailCodes => {
            sqlx::query_scalar!("SELECT clean_up_email_codes()")
                .fetch_one(connection)
                .await
        }
        OldRecords::WrongEmailCodes => {
            sqlx::query_scalar!("SELECT clean_up_wrong_email_codes()")
                .fetch_one(connection)
                .await
        }
    }
}

/// `None` is a defect of the function. It is logged here, because nobody after this knows it.
fn understood(records: OldRecords, answer: Option<i64>) -> Option<usize> {
    let removed = answer.and_then(|removed| usize::try_from(removed).ok());
    if removed.is_none() {
        let operation = name(records);
        error!(operation, "the function gave an unknown answer");
    }
    removed
}

#[async_trait]
impl CleanUp for PostgresCleanUp {
    async fn remove_batch(&self, records: OldRecords) -> Result<usize, CleanUpError> {
        let session = Session::begin(&self.transactions, self.limits).await;
        let mut session = session.map_err(|_| CleanUpError::Unavailable)?;
        let answer = session
            .run(name(records), async |connection| {
                call(connection, records).await.map_err(|error| {
                    // Also a broken rule, which is usually left to the caller to explain.
                    log(name(records), error);
                    Failure::Refused(RepositoryError::Unavailable)
                })
            })
            .await;
        if let Ok(answer) = answer
            && let Some(removed) = understood(records, answer)
        {
            session.commit().await?;
            return Ok(removed);
        }
        // Frees the locks. If this fails, PostgreSQL rolls back in any case.
        let _ = session.rollback().await;
        Err(CleanUpError::Unavailable)
    }
}

use std::time::Duration;

use application::ports::{CommitError, RepositoryError, UnitOfWorkError};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use tokio::time::timeout;
use tracing::warn;

use super::AccountLimits;
use super::error::{Failure, code, log};

/// One open transaction, and whether it may still be committed.
///
/// If it is dropped, SQLx rolls it back before the connection is used again, or closes the
/// connection.
pub(super) struct Session {
    transaction: Transaction<'static, Postgres>,
    /// The first failure, for good. PostgreSQL answers the `COMMIT` of a failed transaction
    /// by rolling back, and SQLx does not report that.
    state: Result<(), RepositoryError>,
    answer: Duration,
}

impl Session {
    pub async fn begin(pool: &PgPool, limits: AccountLimits) -> Result<Self, RepositoryError> {
        // Zero would mean no limit.
        let lock = format!("{}ms", limits.lock.as_millis().max(1));
        let begun = async {
            let mut transaction = pool.begin().await?;
            sqlx::query_scalar!("SELECT set_config('lock_timeout', $1, true)", lock)
                .fetch_one(&mut *transaction)
                .await?;
            Ok(transaction)
        };
        Ok(Self {
            transaction: in_time(limits.answer, "begin", begun).await?,
            state: Ok(()),
            answer: limits.answer,
        })
    }

    /// Runs one operation. After a failure, the transaction accepts nothing more.
    pub async fn run<T>(
        &mut self,
        name: &'static str,
        operation: impl AsyncFnOnce(&mut PgConnection) -> Result<T, Failure>,
    ) -> Result<T, RepositoryError> {
        self.state?;
        // Stays like this if the caller stops waiting: nobody knows then what was stored.
        self.state = Err(RepositoryError::Unavailable);
        let result = in_time(self.answer, name, operation(&mut self.transaction)).await;
        self.state = result.as_ref().map(|_| ()).map_err(|error| *error);
        result
    }

    /// Refuses an operation without asking PostgreSQL.
    pub fn refuse<T>(&mut self, reason: RepositoryError) -> Result<T, RepositoryError> {
        self.state?;
        self.state = Err(reason);
        Err(reason)
    }

    /// For the lock, whose failure has a meaning of its own.
    pub async fn lock<T>(
        &mut self,
        statement: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
    ) -> Result<T, Failure> {
        let answer = timeout(self.answer, statement(&mut self.transaction)).await;
        // The only error of SQLx that means "not in time".
        let answer = answer.unwrap_or(Err(sqlx::Error::PoolTimedOut));
        answer.map_err(Failure::from)
    }

    pub async fn commit(self) -> Result<(), CommitError> {
        if self.state.is_err() {
            // PostgreSQL undoes it in any case, also if this does not arrive.
            let _ = self.rollback().await;
            return Err(CommitError::RolledBack);
        }
        let Ok(committed) = timeout(self.answer, self.transaction.commit()).await else {
            warn!("PostgreSQL did not confirm a commit in time");
            return Err(CommitError::OutcomeUnknown);
        };
        committed.map_err(|error| {
            let code = code(&error).unwrap_or_default();
            log("commit", error);
            // Only a broken rule or a conflict is certain. A session can also end between
            // storing the data and the answer.
            if code.starts_with("23") || code.starts_with("40") {
                CommitError::RolledBack
            } else {
                CommitError::OutcomeUnknown
            }
        })
    }

    pub async fn rollback(self) -> Result<(), UnitOfWorkError> {
        in_time(self.answer, "roll back", async {
            Ok(self.transaction.rollback().await?)
        })
        .await
        .map_err(|_| UnitOfWorkError::Unavailable)
    }
}

pub(super) async fn in_time<T>(
    limit: Duration,
    name: &'static str,
    operation: impl Future<Output = Result<T, Failure>>,
) -> Result<T, RepositoryError> {
    match timeout(limit, operation).await {
        Ok(result) => result.map_err(|failure| failure.explain(name)),
        Err(_) => {
            warn!(operation = name, "PostgreSQL did not answer in time");
            Err(RepositoryError::Unavailable)
        }
    }
}

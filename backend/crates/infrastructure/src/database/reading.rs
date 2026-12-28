use std::time::Duration;

use sqlx::pool::PoolConnection;
use sqlx::{PgConnection, PgPool, Postgres};
use tokio::time::timeout;

/// For one read, after a connection was free. Shorter than the limit of PostgreSQL for a
/// statement, so it also ends a read that is only slow.
pub(super) const READ_LIMIT: Duration = Duration::from_secs(5);

/// The connections for plain reads, which never wait for a transaction (ADR-0009).
#[derive(Clone)]
pub(super) struct Reads(PgPool);

/// A connection in use. Unless it is given back, it is closed at once and its place in the
/// pool is free. The usual way back would first wait for an answer, for as long as it takes.
struct InUse(Option<PoolConnection<Postgres>>);

impl InUse {
    fn give_back(mut self) {
        drop(self.0.take());
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        if let Some(connection) = self.0.take() {
            drop(connection.detach());
        }
    }
}

impl Reads {
    pub const fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn close(&self) {
        self.0.close().await;
    }

    /// Runs one read. If there is no answer in time, or if the caller stops waiting, the
    /// connection is closed.
    pub async fn read<T>(
        &self,
        limit: Duration,
        read: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
    ) -> Result<T, sqlx::Error> {
        let mut connection = InUse(Some(self.0.acquire().await?));
        // Always there until it is given back.
        let open = connection.0.as_mut().ok_or(sqlx::Error::PoolClosed)?;
        let answer = timeout(limit, read(open)).await;
        // The only error of SQLx that means "not in time".
        let answer = answer.map_err(|_| sqlx::Error::PoolTimedOut)?;
        connection.give_back();
        answer
    }
}

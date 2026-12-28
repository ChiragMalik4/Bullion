use std::time::Duration;

use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection as _, PgConnection};
use tokio::sync::Mutex;
use tokio::time::timeout;

use super::DatabaseError;

const PING_LIMIT: Duration = Duration::from_secs(2);

/// The connection that shows whether the database answers (ADR-0009). It belongs to no pool,
/// so requests can neither use it nor delay it.
pub(super) struct Check {
    options: PgConnectOptions,
    state: Mutex<State>,
}

enum State {
    /// Without a connection after a failure.
    Open(Option<PgConnection>),
    Closed,
}

impl Check {
    pub fn new(options: PgConnectOptions, first: PgConnection) -> Self {
        Self {
            options,
            state: Mutex::new(State::Open(Some(first))),
        }
    }

    /// Asks over the connection, or over a new one if the last attempt failed. A connection
    /// that does not answer in time is dropped, because it may never answer again.
    pub async fn ping(&self) -> Result<(), DatabaseError> {
        let answer = timeout(PING_LIMIT, async {
            let mut state = self.state.lock().await;
            let State::Open(connection) = &mut *state else {
                return Err(sqlx::Error::PoolClosed);
            };
            // Taken out, so whatever ends this attempt also ends the connection.
            let mut current = match connection.take() {
                Some(current) => current,
                None => PgConnection::connect_with(&self.options).await?,
            };
            sqlx::query_scalar!("SELECT 1")
                .fetch_one(&mut current)
                .await?;
            *connection = Some(current);
            Ok(())
        });
        Ok(answer.await.map_err(|_| DatabaseError::TimedOut)??)
    }

    pub async fn close(&self) {
        let state = std::mem::replace(&mut *self.state.lock().await, State::Closed);
        if let State::Open(Some(connection)) = state {
            // PostgreSQL notices the end in any case.
            let _ = connection.close().await;
        }
    }
}

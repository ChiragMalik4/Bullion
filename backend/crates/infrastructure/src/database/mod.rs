//! The connection to PostgreSQL (ADR-0009).
//!
//! Only the composition root and the migration command connect. SQLx fills whatever it is not
//! told from variables such as `PGHOST`, or from a password file. Every option that could
//! change where or how Bullion connects is therefore set here.

mod accounts;
mod error;
mod mode;
mod schema;

use std::net::Ipv4Addr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::{Connection as _, PgConnection, PgPool};
use tokio::time::timeout;

pub use accounts::{AccountLimits, PostgresAccounts, PostgresUsers};
pub use error::DatabaseError;
pub use schema::{MigrationError, SchemaProblem, migrate};

/// The only supported address. Another one needs TLS first.
const HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;
const APPLICATION: &str = "bullion_app";
const MIGRATOR: &str = "bullion_migrator";

/// For the first connection.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// For a free connection, so that a request fails instead of waiting for long.
const ACQUIRE_LIMIT: Duration = Duration::from_secs(3);
const PING_LIMIT: Duration = Duration::from_secs(2);
const CONNECTIONS: u32 = 10;

/// Where the database is, and the password of the role that uses it. Never printed.
#[derive(Clone, Copy)]
pub struct DatabaseAccess<'a> {
    pub port: u16,
    pub name: &'a str,
    pub password: &'a str,
}

impl DatabaseAccess<'_> {
    fn options(self, role: &str, program: &str) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .host(&HOST.to_string())
            // Stronger than the host, so PGHOSTADDR cannot lead elsewhere.
            .hostaddr(HOST)
            .port(self.port)
            .database(self.name)
            .username(role)
            .password(self.password)
            .ssl_mode(PgSslMode::Disable)
            .application_name(program)
    }
}

/// Connects without a pool, which would retry and then hide the reason of a failure.
async fn connect_once(options: &PgConnectOptions) -> Result<PgConnection, DatabaseError> {
    let connection = timeout(CONNECT_LIMIT, PgConnection::connect_with(options)).await;
    Ok(connection.map_err(|_| DatabaseError::TimedOut)??)
}

/// The database of a running server, used as the role `bullion_app`.
#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    /// Proves that the database accepts the connection. Does not retry.
    pub async fn connect(access: DatabaseAccess<'_>) -> Result<Self, DatabaseError> {
        let options = access.options(APPLICATION, "bullion-server").options([
            ("statement_timeout", "10s"),
            ("idle_in_transaction_session_timeout", "30s"),
        ]);
        let first = connect_once(&options).await?;
        first.close().await?;
        let pool = PgPoolOptions::new()
            .max_connections(CONNECTIONS)
            .acquire_timeout(ACQUIRE_LIMIT)
            .connect_lazy_with(options);
        Ok(Self { pool })
    }

    /// Whether the database answers at this moment.
    pub async fn ping(&self) -> Result<(), DatabaseError> {
        let answer = sqlx::query_scalar!("SELECT 1").fetch_one(&self.pool);
        timeout(PING_LIMIT, answer)
            .await
            .map_err(|_| DatabaseError::TimedOut)??;
        Ok(())
    }

    /// Ends every connection. Waits for the ones in use.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

//! The connection to PostgreSQL (ADR-0009).
//!
//! Only the composition root and the migration command connect. SQLx fills whatever it is not
//! told from variables such as `PGHOST`, or from a password file. Every option that could
//! change where or how Bullion connects is therefore set here.

mod accounts;
mod check;
mod error;
mod mode;
mod reading;
mod schema;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::{Connection as _, PgConnection, PgPool};
use tokio::time::timeout;

use self::check::Check;
use self::reading::Reads;

pub use accounts::{
    AccountLimits, PostgresAccounts, PostgresCleanUp, PostgresCodes, PostgresCredentials,
    PostgresDeletion, PostgresOwnCredentials, PostgresSessions, PostgresUsers,
};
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
/// Each keeps its connection until its transaction ends.
const FOR_TRANSACTIONS: u32 = 6;
const FOR_READS: u32 = 4;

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
///
/// Has at most 11 connections, for three purposes that cannot take them from each other:
/// slow registrations or orders never stop a plain read, and neither makes the database look
/// lost (ADR-0009).
#[derive(Clone)]
pub struct Database {
    transactions: PgPool,
    reads: Reads,
    check: Arc<Check>,
}

impl Database {
    /// Proves that the database accepts the connection. Does not retry.
    pub async fn connect(access: DatabaseAccess<'_>) -> Result<Self, DatabaseError> {
        let options = access.options(APPLICATION, "bullion-server").options([
            ("statement_timeout", "10s"),
            ("idle_in_transaction_session_timeout", "30s"),
        ]);
        let first = connect_once(&options).await?;
        let pool = |connections| {
            PgPoolOptions::new()
                .max_connections(connections)
                .acquire_timeout(ACQUIRE_LIMIT)
                .connect_lazy_with(options.clone())
        };
        Ok(Self {
            transactions: pool(FOR_TRANSACTIONS),
            reads: Reads::new(pool(FOR_READS)),
            check: Arc::new(Check::new(options, first)),
        })
    }

    /// Whether the database answers at this moment.
    pub async fn ping(&self) -> Result<(), DatabaseError> {
        self.check.ping().await
    }

    /// Ends every connection. Waits for the ones in use, but for none longer because of
    /// another.
    pub async fn close(&self) {
        tokio::join!(
            self.transactions.close(),
            self.reads.close(),
            self.check.close()
        );
    }
}

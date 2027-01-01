//! The adapter for PostgreSQL with a real database. Every test gets an empty one, made and
//! migrated by the role `bullion_migrator`. Run with `npm run db:test`.
#![allow(clippy::unwrap_used, reason = "test code")]

mod accounts;
mod audit;
mod cleanup;
mod cleanup_adapter;
mod codes;
mod connections;
mod contracts;
mod deletion;
mod deletion_service;
mod failures;
#[path = "../postponed/mod.rs"]
mod postponed;
mod registration;
#[path = "../../../server/tests/postgres/relay.rs"]
mod relay;
mod schema;
mod sessions;
mod tables;
mod user_deletion;

use std::env;
use std::sync::LazyLock;

use infrastructure::{Database, DatabaseAccess};
use sqlx::{AssertSqlSafe, PgPool};
use tracing::Dispatch;

/// Refused by PostgreSQL because of missing rights.
const FORBIDDEN: &str = "42501";

/// Listen for as long as the tests run, but hear nothing. `tracing` remembers for each line of
/// code whether anybody listens. While there is only one listener, it asks the thread that comes
/// there first, and that may be a test without one: a test that reads the log would then miss the
/// line. With two, it asks all of them.
static LISTENERS: LazyLock<[Dispatch; 2]> =
    LazyLock::new(|| [(); 2].map(|()| Dispatch::new(failures::Log::default())));

fn password(setting: &str) -> String {
    env::var(setting).unwrap()
}

/// How the program would reach the database of this test.
struct Access {
    port: u16,
    name: String,
    server: String,
    migrator: String,
}

impl Access {
    fn new(pool: &PgPool) -> Self {
        LazyLock::force(&LISTENERS);
        let options = pool.connect_options();
        Self {
            port: options.get_port(),
            name: options.get_database().unwrap().to_owned(),
            server: password("DATABASE_PASSWORD"),
            migrator: password("MIGRATION_DATABASE_PASSWORD"),
        }
    }

    fn with<'a>(&'a self, password: &'a str) -> DatabaseAccess<'a> {
        DatabaseAccess {
            port: self.port,
            name: &self.name,
            password,
        }
    }

    async fn connect(&self) -> Database {
        self.connect_at(self.port).await
    }

    async fn connect_at(&self, port: u16) -> Database {
        let access = DatabaseAccess {
            port,
            ..self.with(&self.server)
        };
        Database::connect(access).await.unwrap()
    }

    /// A real login of the role of the server, for statements that the server never sends.
    async fn as_server(&self, pool: &PgPool) -> PgPool {
        let options = pool.connect_options();
        let options = options.as_ref().clone();
        let options = options.username("bullion_app").password(&self.server);
        PgPool::connect_with(options).await.unwrap()
    }
}

async fn run(pool: &PgPool, sql: &str) -> Result<u64, String> {
    let result = sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(pool)
        .await;
    result.map(|done| done.rows_affected()).map_err(|error| {
        let error = error.into_database_error().unwrap();
        error.code().unwrap().into_owned()
    })
}

async fn column(pool: &PgPool, sql: &'static str) -> Vec<String> {
    sqlx::query_scalar(sql).fetch_all(pool).await.unwrap()
}

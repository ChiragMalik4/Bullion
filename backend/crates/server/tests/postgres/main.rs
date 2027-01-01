//! Runs the real programs with a real PostgreSQL. Every test gets a database of its own.
//! Run with `npm run db:test`.
#![allow(clippy::unwrap_used, reason = "test code")]

mod auth;
mod cleanup;
mod codes;
#[path = "../common/mod.rs"]
mod common;
mod deletion;
mod http;
mod loss;
mod relay;
mod sessions;
mod start;

use std::env;
use std::time::Duration;

use serde_json::Value;
use sqlx::PgPool;

use common::Running;

fn body(reply: &str) -> Value {
    serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap()
}

/// The database of one test.
struct Db {
    pool: PgPool,
    port: String,
    name: String,
    password: String,
    migrator: String,
}

impl Db {
    fn new(pool: PgPool) -> Self {
        let options = pool.connect_options();
        Self {
            port: options.get_port().to_string(),
            name: options.get_database().unwrap().to_owned(),
            password: env::var("DATABASE_PASSWORD").unwrap(),
            migrator: env::var("MIGRATION_DATABASE_PASSWORD").unwrap(),
            pool,
        }
    }

    /// Those of the database, followed by others, which count if a name appears twice.
    fn settings<'a>(&'a self, others: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut settings = vec![
            ("DATABASE_PORT", self.port.as_str()),
            ("DATABASE_NAME", &self.name),
            ("DATABASE_PASSWORD", &self.password),
            ("MIGRATION_DATABASE_PASSWORD", &self.migrator),
        ];
        settings.extend(others);
        settings
    }

    fn start(&self, settings: &[(&str, &str)]) -> Running {
        Running::start(&self.settings(settings))
    }

    /// Does not wait until the server listens.
    fn launch(&self) -> Running {
        Running::server(&self.settings(&[]))
    }

    fn refusal(&self, settings: &[(&str, &str)]) -> String {
        common::refusal(&self.settings(settings))
    }

    async fn run(&self, sql: &'static str) {
        sqlx::query(sql).execute(&self.pool).await.unwrap();
    }

    async fn column(&self, sql: &'static str) -> Vec<String> {
        let rows = sqlx::query_scalar(sql).fetch_all(&self.pool).await;
        rows.unwrap()
    }

    /// PostgreSQL notices a little later that a program has ended. Until then the database of
    /// the test cannot be removed.
    async fn unused(&self) {
        let others = "SELECT pid::text FROM pg_stat_activity
                      WHERE datname = current_database() AND usename = 'bullion_app'";
        for _ in 0..100 {
            if self.column(others).await.is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("a program is still connected");
    }
}

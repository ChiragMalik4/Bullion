//! The migrations, the mode of the market data, the rights of the server and the connection.

use std::time::{Duration, Instant};

use application::MarketDataMode::{Real, Simulated};
use infrastructure::{
    Database, DatabaseAccess, DatabaseError, MigrationError, SchemaProblem, migrate,
};
use sqlx::PgPool;
use sqlx::SqlSafeStr as _;
use sqlx::migrate::{Migration, MigrationType, Migrator};
use time::OffsetDateTime;
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::{Access, FORBIDDEN, column, run};

const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;

// Migrations

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn migrating_twice_changes_nothing(pool: PgPool) {
    let access = Access::new(&pool);
    let first = migrate(access.with(&access.migrator)).await.unwrap();
    let applied = "SELECT version || ' ' || installed_on FROM _sqlx_migrations ORDER BY version";
    let before = column(&pool, applied).await;
    assert_eq!(before.len() as i64, first);
    assert_eq!(migrate(access.with(&access.migrator)).await, Ok(first));
    assert_eq!(column(&pool, applied).await, before);
    let tables = "SELECT tablename::text FROM pg_tables WHERE schemaname = 'public' ORDER BY 1";
    let expected = [
        "_sqlx_migrations",
        "accounts",
        "audit_log",
        "auth_sessions",
        "cash_ledger_entries",
        "email_codes",
        "market_data_mode",
        "portfolios",
        "refresh_tokens",
        "users",
        "watchlists",
        "wrong_email_codes",
    ];
    assert_eq!(column(&pool, tables).await, expected);
}

#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn parallel_runs_apply_every_migration_once(pool: PgPool) {
    let access = Access::new(&pool);
    let run = || migrate(access.with(&access.migrator));
    let (a, b, c) = tokio::join!(run(), run(), run());
    assert!(a.is_ok() && a == b && b == c, "{a:?} {b:?} {c:?}");
    let count = column(&pool, "SELECT count(*)::text FROM _sqlx_migrations").await;
    assert_eq!(count, [a.unwrap().to_string()]);
}

/// SQLx itself would wait forever.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn a_run_gives_up_if_another_one_never_ends(pool: PgPool) {
    let access = Access::new(&pool);
    let mut other = pool.acquire().await.unwrap();
    // The lock of SQLx: a fixed number, multiplied by the CRC-32 of the database name.
    let lock = "SELECT pg_advisory_lock(1026731422 * crc32(current_database()::text::bytea))";
    sqlx::query(lock).execute(&mut *other).await.unwrap();
    let start = Instant::now();
    let run = migrate(access.with(&access.migrator));
    let result = timeout(Duration::from_secs(20), run).await;
    assert_eq!(result.expect("still waiting"), Err(MigrationError::Busy));
    let waited = start.elapsed();
    assert!((9..15).contains(&waited.as_secs()), "{waited:?}");
}

/// Uses SQLx directly, because the program has no broken migration.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failed_migration_leaves_nothing_behind(pool: PgPool) {
    let access = Access::new(&pool);
    let applied = "SELECT version::text FROM _sqlx_migrations ORDER BY version";
    let before = column(&pool, applied).await;
    let broken = "CREATE TABLE half_done (id int); SELECT 1 / 0;";
    let version = 9_999;
    let kind = MigrationType::Simple;
    let migration = Migration::new(version, "broken".into(), kind, broken.into_sql_str(), false);
    let mut migrator = Migrator::with_migrations(vec![migration]);
    migrator.set_ignore_missing(true);
    let error = migrator.run(&pool).await.unwrap_err();
    let division_by_zero = DatabaseError::Reported("22012".to_owned());
    assert_eq!(
        MigrationError::from(error),
        MigrationError::Failed(version, division_by_zero)
    );
    assert_eq!(column(&pool, applied).await, before);
    let table = column(
        &pool,
        "SELECT coalesce(to_regclass('half_done')::text, '-')",
    )
    .await;
    assert_eq!(table, ["-"]);
    // The server and the command go on as if nothing had happened.
    assert_eq!(access.connect().await.check_schema().await, Ok(()));
    assert!(migrate(access.with(&access.migrator)).await.is_ok());
}

/// Every difference between the applied migrations and those of the program.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn only_the_own_schema_is_accepted(pool: PgPool) {
    let access = Access::new(&pool);
    let database = access.connect().await;
    assert_eq!(database.check_schema().await, Ok(()));
    let last: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    for (change, undo, problem, migrates) in [
        (
            "INSERT INTO _sqlx_migrations VALUES (9999, 'later', now(), true, 'x', 0)",
            "DELETE FROM _sqlx_migrations WHERE version = 9999",
            SchemaProblem::Newer(9_999),
            false,
        ),
        (
            "UPDATE _sqlx_migrations SET checksum = checksum || 'x' WHERE version = 1",
            "UPDATE _sqlx_migrations SET checksum = substr(checksum, 1, 48) WHERE version = 1",
            SchemaProblem::Changed(1),
            false,
        ),
        (
            "ALTER TABLE _sqlx_migrations RENAME TO hidden",
            "ALTER TABLE hidden RENAME TO _sqlx_migrations",
            SchemaProblem::NeverMigrated,
            true,
        ),
        (
            "REVOKE SELECT ON _sqlx_migrations FROM bullion_app",
            "GRANT SELECT ON _sqlx_migrations TO bullion_app",
            SchemaProblem::NeverMigrated,
            true,
        ),
    ] {
        run(&pool, change).await.unwrap();
        let expected = Err(DatabaseError::Schema(problem.clone()));
        assert_eq!(database.check_schema().await, expected, "{change}");
        if !migrates {
            let result = migrate(access.with(&access.migrator)).await;
            assert_eq!(result, Err(MigrationError::Schema(problem)), "{change}");
        }
        run(&pool, undo).await.unwrap();
        assert_eq!(database.check_schema().await, Ok(()), "{undo}");
    }
    assert_eq!(migrate(access.with(&access.migrator)).await, Ok(last));
}

// Constraints

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn there_is_one_known_mode_or_none(pool: PgPool) {
    const CHECK: &str = "23514";
    const NOT_NULL: &str = "23502";
    const UNIQUE: &str = "23505";
    for (values, code) in [
        ("(true, 'OTHER', now())", CHECK),
        ("(true, 'simulated', now())", CHECK),
        ("(false, 'SIMULATED', now())", CHECK),
        ("(NULL, 'SIMULATED', now())", NOT_NULL),
        ("(true, NULL, now())", NOT_NULL),
        ("(true, 'SIMULATED', NULL)", NOT_NULL),
    ] {
        let sql = format!("INSERT INTO market_data_mode VALUES {values}");
        assert_eq!(run(&pool, &sql).await, Err(code.to_owned()), "{values}");
    }
    let insert =
        |mode| format!("INSERT INTO market_data_mode (mode, set_at) VALUES ('{mode}', now())");
    assert_eq!(run(&pool, &insert("REAL")).await, Ok(1));
    for mode in ["REAL", "SIMULATED"] {
        assert_eq!(run(&pool, &insert(mode)).await, Err(UNIQUE.to_owned()));
    }
}

// Rights

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_server_can_change_neither_the_schema_nor_the_mode(pool: PgPool) {
    let server = Access::new(&pool).as_server(&pool).await;
    let insert = "INSERT INTO market_data_mode (mode, set_at) VALUES ('SIMULATED', now())";
    assert_eq!(run(&server, insert).await, Ok(1));
    for sql in [
        "UPDATE market_data_mode SET mode = 'REAL'",
        "UPDATE market_data_mode SET set_at = now()",
        "DELETE FROM market_data_mode",
        "TRUNCATE market_data_mode",
        "ALTER TABLE market_data_mode ADD COLUMN x int",
        "DROP TABLE market_data_mode",
        "GRANT UPDATE ON market_data_mode TO bullion_app",
        "CREATE TABLE x (id int)",
        "CREATE INDEX x ON market_data_mode (mode)",
        "CREATE FUNCTION x() RETURNS int LANGUAGE sql AS 'SELECT 1'",
        "CREATE SCHEMA x",
        "CREATE ROLE x",
        "CREATE DATABASE x",
        "SET ROLE bullion_migrator",
        "INSERT INTO _sqlx_migrations VALUES (9999, 'x', now(), true, 'x', 0)",
        "UPDATE _sqlx_migrations SET success = false",
        "DELETE FROM _sqlx_migrations",
    ] {
        let result = run(&server, sql).await;
        if sql.starts_with("GRANT") {
            // PostgreSQL only warns if nothing could be granted; the complete list of rights
            // is compared below.
            assert!(result.is_ok() || result == Err(FORBIDDEN.to_owned()));
        } else {
            assert_eq!(result, Err(FORBIDDEN.to_owned()), "{sql}");
        }
    }
    server.close().await;
    let mode = column(&pool, "SELECT mode FROM market_data_mode").await;
    assert_eq!(mode, ["SIMULATED"]);
}

/// Read from PostgreSQL, so a later table or function cannot be forgotten: whoever adds one
/// must add its rights to this list.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn only_the_listed_rights_exist(pool: PgPool) {
    let rights = "
        SELECT c.relname || ' ' || a.privilege_type || ' ' ||
               CASE a.grantee WHEN 0 THEN 'EVERYONE' ELSE a.grantee::regrole::text END
        FROM pg_class c CROSS JOIN LATERAL aclexplode(c.relacl) a
        WHERE c.relnamespace = 'public'::regnamespace AND a.grantee <> c.relowner
        UNION ALL
        SELECT c.relname || '.' || t.attname || ' ' || a.privilege_type
        FROM pg_attribute t JOIN pg_class c ON c.oid = t.attrelid
        CROSS JOIN LATERAL aclexplode(t.attacl) a
        WHERE c.relnamespace = 'public'::regnamespace
        UNION ALL
        SELECT p.proname || ' ' || a.privilege_type || ' ' ||
               CASE a.grantee WHEN 0 THEN 'EVERYONE' ELSE a.grantee::regrole::text END
        FROM pg_proc p CROSS JOIN LATERAL aclexplode(coalesce(p.proacl, acldefault('f', p.proowner))) a
        WHERE p.pronamespace = 'public'::regnamespace AND a.grantee <> p.proowner
        ORDER BY 1";
    let expected = [
        "_sqlx_migrations SELECT bullion_app",
        "accounts INSERT bullion_app",
        "accounts SELECT bullion_app",
        "accounts.account_kind UPDATE",
        "audit_log INSERT bullion_app",
        "auth_sessions INSERT bullion_app",
        "auth_sessions.created_at SELECT",
        "auth_sessions.device_label SELECT",
        "auth_sessions.expires_at SELECT",
        "auth_sessions.expires_at UPDATE",
        "auth_sessions.id SELECT",
        "auth_sessions.last_used_at SELECT",
        "auth_sessions.last_used_at UPDATE",
        "auth_sessions.revoke_reason UPDATE",
        "auth_sessions.revoked_at SELECT",
        "auth_sessions.revoked_at UPDATE",
        "auth_sessions.user_id SELECT",
        "cash_ledger_entries INSERT bullion_app",
        "cash_ledger_entries SELECT bullion_app",
        "clean_up_email_codes EXECUTE bullion_app",
        "clean_up_refresh_tokens EXECUTE bullion_app",
        "clean_up_sessions EXECUTE bullion_app",
        "clean_up_wrong_email_codes EXECUTE bullion_app",
        "delete_user EXECUTE bullion_app",
        "email_codes INSERT bullion_app",
        "email_codes.code_hash SELECT",
        "email_codes.created_at SELECT",
        "email_codes.ended_at SELECT",
        "email_codes.ended_at UPDATE",
        "email_codes.id SELECT",
        "email_codes.purpose SELECT",
        "email_codes.user_id SELECT",
        "market_data_mode INSERT bullion_app",
        "market_data_mode SELECT bullion_app",
        "portfolios INSERT bullion_app",
        "portfolios SELECT bullion_app",
        "portfolios.archived_at UPDATE",
        "portfolios.cash_balance_paise UPDATE",
        "portfolios.charges_total_paise UPDATE",
        "portfolios.realized_pnl_gross_paise UPDATE",
        "portfolios.realized_pnl_net_paise UPDATE",
        "portfolios.status UPDATE",
        "portfolios.version UPDATE",
        "refresh_tokens INSERT bullion_app",
        "refresh_tokens.session_id SELECT",
        "refresh_tokens.token_hash SELECT",
        "refresh_tokens.used_at SELECT",
        "refresh_tokens.used_at UPDATE",
        "users INSERT bullion_app",
        "users.created_at SELECT",
        "users.display_name SELECT",
        "users.email SELECT",
        "users.email_verified_at SELECT",
        "users.email_verified_at UPDATE",
        "users.id SELECT",
        "users.password_hash SELECT",
        "users.password_hash UPDATE",
        "watchlists INSERT bullion_app",
        "wrong_email_codes INSERT bullion_app",
        "wrong_email_codes.attempted_at SELECT",
        "wrong_email_codes.purpose SELECT",
        "wrong_email_codes.user_id SELECT",
    ];
    assert_eq!(column(&pool, rights).await, expected);
    let owners = "SELECT DISTINCT tableowner::text FROM pg_tables WHERE schemaname = 'public'";
    assert_eq!(column(&pool, owners).await, ["bullion_migrator"]);
    let roles = "
        SELECT rolname || ' ' || rolcanlogin || ' ' || (rolsuper OR rolcreaterole OR rolreplication
               OR rolbypassrls) || ' ' || (SELECT count(*) FROM pg_auth_members m WHERE m.member = r.oid)
        FROM pg_roles r WHERE rolname IN ('bullion_app', 'bullion_migrator') ORDER BY 1";
    let expected = ["bullion_app true false 0", "bullion_migrator true false 0"];
    assert_eq!(column(&pool, roles).await, expected);
}

// The mode of the market data

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_mode_is_recorded_once(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    assert_eq!(database.recorded_mode().await, Ok(None));
    assert_eq!(database.record_mode(Real, NOW).await, Ok(Real));
    assert_eq!(database.record_mode(Simulated, NOW).await, Ok(Real));
    assert_eq!(database.recorded_mode().await, Ok(Some(Real)));
    let time = "SELECT extract(epoch FROM set_at)::bigint::text FROM market_data_mode";
    assert_eq!(column(&pool, time).await, ["0"]);
}

/// The first transaction is still open when the second begins, so the second must wait.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_two_modes_recorded_at_once_one_wins(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let mut first = pool.begin().await.unwrap();
    let insert = "INSERT INTO market_data_mode (mode, set_at) VALUES ('REAL', now())";
    sqlx::query(insert).execute(&mut *first).await.unwrap();
    let second = tokio::spawn({
        let database = database.clone();
        async move { database.record_mode(Simulated, NOW).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "did not wait for the first");
    first.commit().await.unwrap();
    assert_eq!(second.await.unwrap(), Ok(Real));

    run(&pool, "DELETE FROM market_data_mode").await.unwrap();
    let (a, b) = tokio::join!(
        database.record_mode(Simulated, NOW),
        database.record_mode(Real, NOW)
    );
    assert_eq!(a, b);
}

// The connection

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failed_connection_has_a_clear_reason(pool: PgPool) {
    let access = Access::new(&pool);
    let connect = async |port, name, password| {
        let access = DatabaseAccess {
            port,
            name,
            password,
        };
        Database::connect(access).await.err().unwrap()
    };
    let (port, name, server) = (access.port, &*access.name, &*access.server);
    let wrong = connect(port, name, "private-value").await;
    assert_eq!(wrong, DatabaseError::LoginRefused);
    assert!(!format!("{wrong} {wrong:?}").contains("private"));
    // Each role has its own password.
    let other = connect(port, name, &access.migrator).await;
    assert_eq!(other, DatabaseError::LoginRefused);
    let unknown = connect(port, "no_such_database", server).await;
    assert_eq!(unknown, DatabaseError::UnknownDatabase);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let silent = listener.local_addr().unwrap().port();
    let start = Instant::now();
    let late = connect(silent, name, server).await;
    assert_eq!(late, DatabaseError::TimedOut);
    assert!((4..8).contains(&start.elapsed().as_secs()));
    drop(listener);
    let refused = connect(silent, name, server).await;
    assert!(
        matches!(refused, DatabaseError::Unreachable(_)),
        "{refused}"
    );
}

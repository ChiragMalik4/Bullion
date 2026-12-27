//! What PostgreSQL itself refuses, whatever the program does. Statements are sent directly.

use sqlx::PgPool;

use super::{Access, FORBIDDEN, column, run};

const CHECK: &str = "23514";
const NOT_NULL: &str = "23502";
const UNIQUE: &str = "23505";
const FOREIGN_KEY: &str = "23503";

/// One user with an account, a funded portfolio and an archived one.
const STORED: &str = "
    INSERT INTO users VALUES (uuid(1)), (uuid(2));
    INSERT INTO accounts VALUES (uuid(1), uuid(1), 'PAPER', now());
    INSERT INTO portfolios VALUES
        (uuid(1), uuid(1), 'ACTIVE', 100, 100, 0, 0, 0, 1, now(), NULL),
        (uuid(2), uuid(1), 'ARCHIVED', 100, 100, 0, 0, 0, 2, now(), now());
    INSERT INTO cash_ledger_entries VALUES (uuid(1), uuid(1), 'INITIAL_CREDIT', 100, 100, now())";

/// SQL with short IDs: `uuid(1)`.
fn with_ids(sql: &str) -> String {
    let mut sql = sql.to_owned();
    for id in 1..=9 {
        let uuid = format!("'00000000-0000-7000-8000-00000000000{id}'::uuid");
        sql = sql.replace(&format!("uuid({id})"), &uuid);
    }
    sql
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn wrong_records_are_refused(pool: PgPool) {
    run(&pool, &with_ids(STORED)).await.unwrap();
    for (table, values, code) in [
        ("accounts", "uuid(3), uuid(2), 'REAL', now()", CHECK),
        ("accounts", "uuid(3), uuid(2), NULL, now()", NOT_NULL),
        ("accounts", "uuid(3), NULL, 'PAPER', now()", NOT_NULL),
        ("accounts", "uuid(3), uuid(1), 'PAPER', now()", UNIQUE),
        ("accounts", "uuid(1), uuid(2), 'PAPER', now()", UNIQUE),
        ("accounts", "uuid(3), uuid(9), 'PAPER', now()", FOREIGN_KEY),
        // A second active portfolio, a used ID, an unknown account.
        (
            "portfolios",
            "uuid(3), uuid(1), 'ACTIVE', 1, 1, 0, 0, 0, 1, now(), NULL",
            UNIQUE,
        ),
        (
            "portfolios",
            "uuid(1), uuid(1), 'ARCHIVED', 1, 1, 0, 0, 0, 1, now(), now()",
            UNIQUE,
        ),
        (
            "portfolios",
            "uuid(3), uuid(9), 'ACTIVE', 1, 1, 0, 0, 0, 1, now(), NULL",
            FOREIGN_KEY,
        ),
        // Status and time do not fit; unknown status.
        (
            "portfolios",
            "uuid(3), uuid(1), 'ARCHIVED', 1, 1, 0, 0, 0, 1, now(), NULL",
            CHECK,
        ),
        (
            "portfolios",
            "uuid(3), uuid(1), 'ACTIVE', 1, 1, 0, 0, 0, 1, now(), now()",
            CHECK,
        ),
        (
            "portfolios",
            "uuid(3), uuid(1), 'CLOSED', 1, 1, 0, 0, 0, 1, now(), now()",
            CHECK,
        ),
        // Capital, cash, charges, version.
        (
            "portfolios",
            "uuid(3), uuid(1), 'ARCHIVED', 0, 1, 0, 0, 0, 1, now(), now()",
            CHECK,
        ),
        (
            "portfolios",
            "uuid(3), uuid(1), 'ARCHIVED', 1, -1, 0, 0, 0, 1, now(), now()",
            CHECK,
        ),
        (
            "portfolios",
            "uuid(3), uuid(1), 'ARCHIVED', 1, 1, 0, 0, -1, 1, now(), now()",
            CHECK,
        ),
        (
            "portfolios",
            "uuid(3), uuid(1), 'ARCHIVED', 1, 1, 0, 0, 0, 0, now(), now()",
            CHECK,
        ),
        // A used ID, a second credit, an unknown portfolio.
        (
            "cash_ledger_entries",
            "uuid(1), uuid(2), 'INITIAL_CREDIT', 1, 1, now()",
            UNIQUE,
        ),
        (
            "cash_ledger_entries",
            "uuid(3), uuid(1), 'INITIAL_CREDIT', 1, 1, now()",
            UNIQUE,
        ),
        (
            "cash_ledger_entries",
            "uuid(3), uuid(9), 'INITIAL_CREDIT', 1, 1, now()",
            FOREIGN_KEY,
        ),
        // Without trades there is no other type.
        (
            "cash_ledger_entries",
            "uuid(3), uuid(2), 'SELL_CREDIT', 1, 1, now()",
            CHECK,
        ),
        (
            "cash_ledger_entries",
            "uuid(3), uuid(2), 'INITIAL_CREDIT', 0, 0, now()",
            CHECK,
        ),
        (
            "cash_ledger_entries",
            "uuid(3), uuid(2), 'INITIAL_CREDIT', -1, -1, now()",
            CHECK,
        ),
        (
            "cash_ledger_entries",
            "uuid(3), uuid(2), 'INITIAL_CREDIT', 2, 1, now()",
            CHECK,
        ),
    ] {
        let sql = with_ids(&format!("INSERT INTO {table} VALUES ({values})"));
        let result = run(&pool, &sql).await;
        assert_eq!(result, Err(code.to_owned()), "{table}: {values}");
    }
}

/// A user or an account that is deleted by mistake takes nothing along, even if the owner of
/// the tables does it.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn nothing_is_deleted_along_with_its_owner(pool: PgPool) {
    run(&pool, &with_ids(STORED)).await.unwrap();
    for table in ["users", "accounts", "portfolios"] {
        let result = run(&pool, &format!("DELETE FROM {table}")).await;
        assert_eq!(result, Err(FOREIGN_KEY.to_owned()), "{table}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_server_has_only_the_rights_it_needs(pool: PgPool) {
    run(&pool, &with_ids(STORED)).await.unwrap();
    let everything = "
        SELECT a::text FROM accounts a UNION ALL SELECT p::text FROM portfolios p
        UNION ALL SELECT e::text FROM cash_ledger_entries e UNION ALL SELECT u::text FROM users u
        ORDER BY 1";
    let before = column(&pool, everything).await;
    let server = Access::new(&pool).as_server(&pool).await;
    for sql in [
        "SELECT * FROM users",
        "INSERT INTO users VALUES (uuid(3))",
        "UPDATE users SET id = id",
        "DELETE FROM users",
        "UPDATE accounts SET id = id",
        "UPDATE accounts SET user_id = uuid(2)",
        "UPDATE accounts SET created_at = now()",
        "DELETE FROM accounts",
        "TRUNCATE accounts CASCADE",
        "UPDATE portfolios SET id = id",
        "UPDATE portfolios SET account_id = account_id",
        "UPDATE portfolios SET initial_capital_paise = 1",
        "UPDATE portfolios SET created_at = now()",
        "DELETE FROM portfolios",
        "TRUNCATE portfolios CASCADE",
        "UPDATE cash_ledger_entries SET id = id",
        "UPDATE cash_ledger_entries SET portfolio_id = uuid(2)",
        "UPDATE cash_ledger_entries SET entry_type = entry_type",
        "UPDATE cash_ledger_entries SET amount_paise = 1, balance_after_paise = 1",
        "UPDATE cash_ledger_entries SET created_at = now()",
        "DELETE FROM cash_ledger_entries",
        "TRUNCATE cash_ledger_entries",
        "SELECT 1 FROM cash_ledger_entries FOR UPDATE",
    ] {
        let result = run(&server, &with_ids(sql)).await;
        assert_eq!(result, Err(FORBIDDEN.to_owned()), "{sql}");
    }
    // The right that locking needs cannot change anything.
    let kind = run(&server, "UPDATE accounts SET account_kind = 'REAL'").await;
    assert_eq!(kind, Err(CHECK.to_owned()));
    let locked = run(&server, "SELECT id FROM accounts FOR UPDATE").await;
    assert!(locked.is_ok(), "{locked:?}");
    server.close().await;
    assert_eq!(column(&pool, everything).await, before);
}

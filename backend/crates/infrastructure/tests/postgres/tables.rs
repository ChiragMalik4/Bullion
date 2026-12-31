//! What PostgreSQL itself refuses, whatever the program does. Statements are sent directly.

use sqlx::PgPool;

use super::{Access, FORBIDDEN, column, run};

const CHECK: &str = "23514";
const NOT_NULL: &str = "23502";
const UNIQUE: &str = "23505";
const FOREIGN_KEY: &str = "23503";

/// One user with an account, a funded portfolio and an archived one, and with what else a
/// registration creates.
const STORED: &str = "
    INSERT INTO users VALUES
        (uuid(1), 'Asha@example.com', NULL, '$argon2id$x', 'Asha', now(), 'draft-1', now(), now()),
        (uuid(2), 'ravi@example.com', NULL, '$argon2id$x', NULL, now(), 'draft-2', now(), now());
    INSERT INTO auth_sessions VALUES
        (uuid(1), uuid(1), now(), now() + interval '1 day', 'Pixel 9', now(), NULL, NULL),
        (uuid(2), uuid(1), now(), now() + interval '1 day', NULL, now(), now(), 'LOGOUT');
    INSERT INTO refresh_tokens VALUES
        (uuid(1), uuid(1), hash(1), now(), NULL), (uuid(4), uuid(1), hash(4), now(), now());
    INSERT INTO watchlists VALUES (uuid(1), uuid(1), 'Watchlist', 0, true, now());
    INSERT INTO audit_log VALUES (uuid(1), uuid(1), 'USER_REGISTERED', 'req_1', now());
    INSERT INTO email_codes VALUES
        (uuid(1), uuid(1), 'VERIFY_EMAIL', hash(1), now(), now()),
        (uuid(2), uuid(1), 'VERIFY_EMAIL', hash(2), now(), NULL);
    INSERT INTO wrong_email_codes VALUES (uuid(1), uuid(1), 'VERIFY_EMAIL', now());
    INSERT INTO accounts VALUES (uuid(1), uuid(1), 'PAPER', now());
    INSERT INTO portfolios VALUES
        (uuid(1), uuid(1), 'ACTIVE', 100, 100, 0, 0, 0, 1, now(), NULL),
        (uuid(2), uuid(1), 'ARCHIVED', 100, 100, 0, 0, 0, 2, now(), now());
    INSERT INTO cash_ledger_entries VALUES (uuid(1), uuid(1), 'INITIAL_CREDIT', 100, 100, now())";

/// SQL with short IDs and hashes: `uuid(1)`, `hash(1)`.
fn with_ids(sql: &str) -> String {
    let mut sql = sql.to_owned();
    for id in 1..=9 {
        let uuid = format!("'00000000-0000-7000-8000-00000000000{id}'::uuid");
        sql = sql.replace(&format!("uuid({id})"), &uuid);
        let hash = format!("decode(repeat('0{id}', 32), 'hex')");
        sql = sql.replace(&format!("hash({id})"), &hash);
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

/// A user of the table, with these values for address, hash, name and version of the notice.
fn user(email: &str, hash: &str, name: &str, notice: &str) -> String {
    format!("uuid(3), {email}, NULL, {hash}, {name}, now(), {notice}, now(), now()")
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn wrong_records_of_a_registration_are_refused(pool: PgPool) {
    run(&pool, &with_ids(STORED)).await.unwrap();
    const HASH: &str = "'$argon2id$x'";
    const NEW: &str = "'new@example.com'";
    let insert = async |table: &str, values: &str| {
        let sql = with_ids(&format!("INSERT INTO {table} VALUES ({values})"));
        run(&pool, &sql).await
    };
    let long = "'x' || repeat('é', 50)";
    for (values, code) in [
        (user("NULL", HASH, "NULL", "'draft-1'"), NOT_NULL),
        (user("''", HASH, "NULL", "'draft-1'"), CHECK),
        (user("'a b@example.com'", HASH, "NULL", "'draft-1'"), CHECK),
        (
            user("E'a\\n@example.com'", HASH, "NULL", "'draft-1'"),
            CHECK,
        ),
        (user("'é@example.com'", HASH, "NULL", "'draft-1'"), CHECK),
        (user("repeat('a', 255)", HASH, "NULL", "'draft-1'"), CHECK),
        // The address of the first user, also in another case.
        (
            user("'Asha@example.com'", HASH, "NULL", "'draft-1'"),
            UNIQUE,
        ),
        (
            user("'aSHA@EXAMPLE.com'", HASH, "NULL", "'draft-1'"),
            UNIQUE,
        ),
        (user(NEW, "NULL", "NULL", "'draft-1'"), NOT_NULL),
        (user(NEW, "'a password'", "NULL", "'draft-1'"), CHECK),
        (user(NEW, HASH, "''", "'draft-1'"), CHECK),
        (user(NEW, HASH, long, "'draft-1'"), CHECK),
        (user(NEW, HASH, "NULL", "NULL"), NOT_NULL),
        (user(NEW, HASH, "NULL", "''"), CHECK),
    ] {
        assert_eq!(
            insert("users", &values).await,
            Err(code.to_owned()),
            "{values}"
        );
    }
    for (table, values, code) in [
        // Unknown user, an end before the start.
        (
            "auth_sessions",
            "uuid(3), uuid(9), now(), now() + interval '1 day', NULL, now()",
            FOREIGN_KEY,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now(), NULL, now()",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), NULL, now(), now() + interval '1 day', NULL, now()",
            NOT_NULL,
        ),
        // Never used, used before the start or at the end; a label of 0 or 51 characters.
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, NULL",
            NOT_NULL,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now() - interval '1 s'",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now() + interval '1 day'",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', '', now()",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', repeat('é', 51), now()",
            CHECK,
        ),
        // Ended without a reason, a reason without an end, an unknown reason.
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now(), now(), NULL",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now(), NULL, 'LOGOUT'",
            CHECK,
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now(), now(), 'OTHER'",
            CHECK,
        ),
        // A second active code for a purpose, a hash that is not an HMAC, an unknown purpose.
        (
            "email_codes",
            "uuid(3), uuid(1), 'VERIFY_EMAIL', hash(3), now()",
            UNIQUE,
        ),
        (
            "email_codes",
            "uuid(3), uuid(2), 'VERIFY_EMAIL', '\\x00', now()",
            CHECK,
        ),
        (
            "email_codes",
            "uuid(3), uuid(2), 'OTHER', hash(3), now()",
            CHECK,
        ),
        (
            "email_codes",
            "uuid(3), uuid(9), 'VERIFY_EMAIL', hash(3), now()",
            FOREIGN_KEY,
        ),
        (
            "email_codes",
            "uuid(3), NULL, 'VERIFY_EMAIL', hash(3), now()",
            NOT_NULL,
        ),
        (
            "wrong_email_codes",
            "uuid(3), uuid(1), 'OTHER', now()",
            CHECK,
        ),
        (
            "wrong_email_codes",
            "uuid(3), uuid(9), 'VERIFY_EMAIL', now()",
            FOREIGN_KEY,
        ),
        (
            "wrong_email_codes",
            "uuid(3), uuid(1), 'VERIFY_EMAIL', NULL",
            NOT_NULL,
        ),
        // A used hash, a second live token of a session, a hash that is not a SHA-256.
        ("refresh_tokens", "uuid(3), uuid(2), hash(1), now()", UNIQUE),
        ("refresh_tokens", "uuid(3), uuid(1), hash(2), now()", UNIQUE),
        ("refresh_tokens", "uuid(3), uuid(2), '\\x00', now()", CHECK),
        (
            "refresh_tokens",
            "uuid(3), uuid(9), hash(2), now()",
            FOREIGN_KEY,
        ),
        // A second default, a used name or position.
        (
            "watchlists",
            "uuid(3), uuid(1), 'Other', 1, true, now()",
            UNIQUE,
        ),
        (
            "watchlists",
            "uuid(3), uuid(1), 'WATCHLIST', 1, false, now()",
            UNIQUE,
        ),
        (
            "watchlists",
            "uuid(3), uuid(1), 'Other', 0, false, now()",
            UNIQUE,
        ),
        ("watchlists", "uuid(3), uuid(2), '', 0, true, now()", CHECK),
        (
            "watchlists",
            "uuid(3), uuid(2), repeat('x', 41), 0, true, now()",
            CHECK,
        ),
        (
            "watchlists",
            "uuid(3), uuid(2), 'Other', -1, true, now()",
            CHECK,
        ),
        (
            "watchlists",
            "uuid(3), uuid(9), 'Other', 0, true, now()",
            FOREIGN_KEY,
        ),
        (
            "audit_log",
            "uuid(3), uuid(1), 'OTHER', 'req_1', now()",
            CHECK,
        ),
        (
            "audit_log",
            "uuid(3), uuid(1), 'USER_REGISTERED', '', now()",
            CHECK,
        ),
        (
            "audit_log",
            "uuid(3), uuid(1), 'USER_REGISTERED', repeat('x', 65), now()",
            CHECK,
        ),
        (
            "audit_log",
            "uuid(3), uuid(9), 'USER_REGISTERED', 'req_1', now()",
            FOREIGN_KEY,
        ),
        // Since M7, the named session must exist when the entry is written (audit.rs).
        (
            "audit_log",
            "uuid(3), uuid(1), 'SESSION_REVOKED', 'req_1', now(), uuid(9)",
            FOREIGN_KEY,
        ),
    ] {
        assert_eq!(
            insert(table, values).await,
            Err(code.to_owned()),
            "{table}: {values}"
        );
    }
    // Any number of used tokens and codes, an active code for each purpose, and every action.
    for (table, values) in [
        (
            "email_codes",
            "uuid(3), uuid(1), 'VERIFY_EMAIL', hash(1), now(), now()",
        ),
        (
            "email_codes",
            "uuid(4), uuid(1), 'RESET_PASSWORD', hash(1), now()",
        ),
        (
            "wrong_email_codes",
            "uuid(3), uuid(1), 'RESET_PASSWORD', now()",
        ),
        (
            "audit_log",
            "uuid(5), uuid(1), 'EMAIL_VERIFIED', 'req_1', now()",
        ),
        (
            "audit_log",
            "uuid(6), uuid(1), 'PASSWORD_RESET', 'req_1', now()",
        ),
        (
            "auth_sessions",
            "uuid(3), uuid(1), now(), now() + interval '1 day', NULL, now(), now(),
             'PASSWORD_RESET'",
        ),
        ("refresh_tokens", "uuid(3), uuid(1), hash(3), now(), now()"),
        (
            "audit_log",
            "uuid(3), uuid(1), 'SESSION_REVOKED', 'req_1', now(), uuid(1)",
        ),
        (
            "audit_log",
            "uuid(4), uuid(1), 'REFRESH_TOKEN_REUSE_DETECTED', 'req_1', now(), uuid(2)",
        ),
    ] {
        assert_eq!(insert(table, values).await, Ok(1), "{table}: {values}");
    }
    // At the limits.
    let name = "repeat('é', 50)";
    let longest = "repeat('a', 254)";
    let valid = insert("users", &user(longest, HASH, name, "'draft-1'")).await;
    assert_eq!(valid, Ok(1));
}

/// Nobody could register before this migration. A user from somewhere else has neither an
/// address nor a password, so it must not go on.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn the_registration_needs_an_empty_table_of_users(pool: PgPool) {
    let mut before = sqlx::migrate!("../../migrations");
    before.migrations.to_mut().truncate(3);
    before.run(&pool).await.unwrap();
    let id = with_ids("INSERT INTO users VALUES (uuid(1))");
    run(&pool, &id).await.unwrap();
    assert!(sqlx::migrate!("../../migrations").run(&pool).await.is_err());
    let applied = "SELECT max(version)::text FROM _sqlx_migrations";
    assert_eq!(column(&pool, applied).await, ["3"]);
    let tables = "SELECT count(*)::text FROM pg_tables WHERE tablename = 'watchlists'";
    assert_eq!(column(&pool, tables).await, ["0"]);

    run(&pool, "DELETE FROM users").await.unwrap();
    sqlx::migrate!("../../migrations").run(&pool).await.unwrap();
}

/// Sessions and tokens of the registration keep every value, and only get a time of last use.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn the_sessions_of_the_registration_stay_as_they_are(pool: PgPool) {
    let mut before = sqlx::migrate!("../../migrations");
    before.migrations.to_mut().truncate(4);
    before.run(&pool).await.unwrap();
    let stored = "
        INSERT INTO users VALUES
            (uuid(1), 'Asha@example.com', NULL, '$argon2id$x', 'Asha', now(), 'draft-1', now(), now());
        INSERT INTO auth_sessions VALUES (uuid(1), uuid(1), now(), now() + interval '1 day');
        INSERT INTO auth_sessions VALUES (uuid(2), uuid(1), now(), now() + interval '2 days');
        INSERT INTO refresh_tokens VALUES (uuid(1), uuid(1), hash(1), now());
        INSERT INTO refresh_tokens VALUES (uuid(2), uuid(2), hash(2), now());
        INSERT INTO audit_log VALUES (uuid(1), uuid(1), 'USER_REGISTERED', 'req_1', now())";
    run(&pool, &with_ids(stored)).await.unwrap();
    let rows = "
        SELECT u::text FROM users u
        UNION ALL SELECT concat_ws(' ', id, user_id, created_at, expires_at) FROM auth_sessions
        UNION ALL SELECT concat_ws(' ', id, session_id, token_hash, issued_at) FROM refresh_tokens
        UNION ALL SELECT concat_ws(' ', id, actor_user_id, action, request_id, created_at)
                  FROM audit_log
        ORDER BY 1";
    let as_registered = column(&pool, rows).await;
    assert_eq!(as_registered.len(), 6);
    sqlx::migrate!("../../migrations").run(&pool).await.unwrap();
    assert_eq!(column(&pool, rows).await, as_registered);
    let added = "SELECT concat_ws(' ', last_used_at = created_at, device_label IS NULL,
                                  revoked_at IS NULL, revoke_reason IS NULL)
                 FROM auth_sessions
                 UNION ALL SELECT (used_at IS NULL)::text FROM refresh_tokens
                 UNION ALL SELECT (session_id IS NULL)::text FROM audit_log";
    let expected = ["t t t t", "t t t t", "true", "true", "true"];
    assert_eq!(column(&pool, added).await, expected);
}

/// The codes come to a database with users, sessions and tokens of M5. Nothing of it changes, and
/// nobody has a code yet.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn everything_stored_before_the_codes_stays_as_it_is(pool: PgPool) {
    let mut before = sqlx::migrate!("../../migrations");
    before.migrations.to_mut().truncate(5);
    before.run(&pool).await.unwrap();
    let with_codes = with_ids(STORED);
    let (first, rest) = with_codes.split_once("INSERT INTO email_codes").unwrap();
    let rest = rest.split_once("INSERT INTO accounts").unwrap().1;
    let stored = format!("{first}INSERT INTO accounts{rest}");
    run(&pool, &stored).await.unwrap();
    let more = "INSERT INTO audit_log VALUES
                    (uuid(2), uuid(1), 'SESSION_REVOKED', 'req_1', now(), uuid(2)),
                    (uuid(3), uuid(1), 'REFRESH_TOKEN_REUSE_DETECTED', 'req_1', now(), uuid(2))";
    run(&pool, &with_ids(more)).await.unwrap();
    let everything = "
        SELECT u::text FROM users u UNION ALL SELECT s::text FROM auth_sessions s
        UNION ALL SELECT t::text FROM refresh_tokens t UNION ALL SELECT w::text FROM watchlists w
        UNION ALL SELECT l::text FROM audit_log l UNION ALL SELECT a::text FROM accounts a
        UNION ALL SELECT p::text FROM portfolios p
        UNION ALL SELECT e::text FROM cash_ledger_entries e
        ORDER BY 1";
    let as_stored = column(&pool, everything).await;
    assert_eq!(as_stored.len(), 14);
    sqlx::migrate!("../../migrations").run(&pool).await.unwrap();
    assert_eq!(column(&pool, everything).await, as_stored);
    let codes = "SELECT (SELECT count(*) FROM email_codes)::text
                 UNION ALL SELECT (SELECT count(*) FROM wrong_email_codes)::text";
    assert_eq!(column(&pool, codes).await, ["0", "0"]);
}

/// A user without an account, for example because it was deleted on purpose before, leaves
/// only an audit entry that names nobody.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn what_belongs_only_to_a_user_goes_with_them(pool: PgPool) {
    run(&pool, &with_ids(STORED)).await.unwrap();
    let account = "DELETE FROM cash_ledger_entries; DELETE FROM portfolios; DELETE FROM accounts";
    run(&pool, account).await.unwrap();
    run(&pool, "DELETE FROM users").await.unwrap();
    let left = "SELECT 'session' FROM auth_sessions UNION ALL SELECT 'token' FROM refresh_tokens
                UNION ALL SELECT 'watchlist' FROM watchlists
                UNION ALL SELECT 'code' FROM email_codes
                UNION ALL SELECT 'attempt' FROM wrong_email_codes
                UNION ALL SELECT 'entry ' || coalesce(actor_user_id::text, '-') FROM audit_log";
    assert_eq!(column(&pool, left).await, ["entry -"]);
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
        UNION ALL SELECT s::text FROM auth_sessions s UNION ALL SELECT t::text FROM refresh_tokens t
        UNION ALL SELECT w::text FROM watchlists w UNION ALL SELECT l::text FROM audit_log l
        UNION ALL SELECT c::text FROM email_codes c
        UNION ALL SELECT w::text FROM wrong_email_codes w
        ORDER BY 1";
    let before = column(&pool, everything).await;
    let server = Access::new(&pool).as_server(&pool).await;
    for sql in [
        "SELECT * FROM users",
        "SELECT adult_declared_at FROM users",
        "SELECT notice_version FROM users",
        "SELECT notice_accepted_at FROM users",
        "INSERT INTO users SELECT * FROM users RETURNING adult_declared_at",
        "UPDATE users SET id = id",
        "UPDATE users SET email = 'x@example.com'",
        "UPDATE users SET display_name = 'x'",
        "UPDATE users SET adult_declared_at = now()",
        "UPDATE users SET notice_version = 'x'",
        "UPDATE users SET notice_accepted_at = now()",
        "UPDATE users SET created_at = now()",
        "DELETE FROM users",
        "TRUNCATE users CASCADE",
        "SELECT * FROM auth_sessions",
        "SELECT revoke_reason FROM auth_sessions",
        "UPDATE auth_sessions SET id = uuid(9)",
        "UPDATE auth_sessions SET user_id = uuid(2)",
        "UPDATE auth_sessions SET device_label = 'x'",
        "UPDATE auth_sessions SET created_at = now()",
        "DELETE FROM auth_sessions",
        "TRUNCATE auth_sessions CASCADE",
        "SELECT * FROM refresh_tokens",
        "SELECT id FROM refresh_tokens",
        "SELECT issued_at FROM refresh_tokens",
        "UPDATE refresh_tokens SET token_hash = hash(9)",
        "UPDATE refresh_tokens SET session_id = uuid(2)",
        "UPDATE refresh_tokens SET issued_at = now()",
        "DELETE FROM refresh_tokens",
        "UPDATE email_codes SET id = uuid(9)",
        "UPDATE email_codes SET user_id = uuid(2)",
        "UPDATE email_codes SET purpose = 'RESET_PASSWORD'",
        "UPDATE email_codes SET code_hash = hash(9)",
        "UPDATE email_codes SET created_at = now()",
        "DELETE FROM email_codes",
        "TRUNCATE email_codes",
        "SELECT id FROM wrong_email_codes",
        "UPDATE wrong_email_codes SET attempted_at = now()",
        "UPDATE wrong_email_codes SET user_id = uuid(2)",
        "UPDATE wrong_email_codes SET purpose = 'RESET_PASSWORD'",
        "DELETE FROM wrong_email_codes",
        "TRUNCATE wrong_email_codes",
        "SELECT id FROM watchlists",
        "UPDATE watchlists SET name = 'x'",
        "DELETE FROM watchlists",
        "SELECT id FROM audit_log",
        "SELECT session_id FROM audit_log",
        "UPDATE audit_log SET request_id = 'x'",
        "DELETE FROM audit_log",
        "TRUNCATE audit_log",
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

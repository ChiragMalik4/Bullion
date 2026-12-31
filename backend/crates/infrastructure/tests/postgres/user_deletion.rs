//! The adapter of the deletion: how it ends when something fails, and what it reports. What the
//! function itself does is tested in `deletion`, and the port in `contracts`.

use std::time::{Duration, Instant};

use application::ports::{
    Clock as _, Deletion, DeletionOrder, UserDeletion as _, UserDeletionError,
};
use domain::{AuditEntryId, PasswordHash, SessionId, UserId};
use infrastructure::{AccountLimits, Database, PostgresDeletion, SystemClock};
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use uuid::Uuid;

use super::contracts::LIMITS;
use super::deletion::{Dump, STORED, dump, hash_of, id, of};
use super::failures::Log;
use super::relay::{Line, Relay};
use super::{Access, column, run};

type Answer = Result<Deletion, UserDeletionError>;

const DELETED: Answer = Ok(Deletion::Deleted);
const UNKNOWN_USER: Answer = Ok(Deletion::UnknownUser);
const INCONSISTENT: Answer = Err(UserDeletionError::Inconsistent);
const UNAVAILABLE: Answer = Err(UserDeletionError::Unavailable);
const OUTCOME_UNKNOWN: Answer = Err(UserDeletionError::OutcomeUnknown);

/// Long enough for a repeated deletion to happen.
const A_WHILE: Duration = Duration::from_millis(500);

async fn store(pool: &PgPool, letters: &[char]) {
    for letter in letters {
        run(pool, &of(*letter, STORED)).await.unwrap();
    }
}

/// The ID of the entry that a deletion of this user leaves.
fn entry_of(letter: char) -> Uuid {
    id(letter, 9)
}

/// The deletion of a user of [`STORED`] with nothing wrong.
async fn delete(deletion: &PostgresDeletion, letter: char) -> Answer {
    delete_at(deletion, letter, SystemClock.now()).await
}

async fn delete_at(deletion: &PostgresDeletion, letter: char, now: OffsetDateTime) -> Answer {
    let order = DeletionOrder {
        user_id: UserId::from_uuid(id(letter, 1)),
        session_id: SessionId::from_uuid(id(letter, 1)),
        compared: &PasswordHash::from_stored(hash_of(letter)),
        entry_id: AuditEntryId::from_uuid(entry_of(letter)),
        now,
    };
    deletion.delete(&order).await
}

fn spawn(deletion: &PostgresDeletion, letter: char) -> JoinHandle<Answer> {
    let deletion = deletion.clone();
    tokio::spawn(async move { delete(&deletion, letter).await })
}

/// Fails unless the user is gone, their entries are anonymous, and nothing else has changed.
fn assert_deleted(before: &Dump, after: &Dump, letter: char) {
    let mark = String::from(letter).repeat(8);
    let mut expected = before.clone();
    for (table, rows) in &mut expected {
        if table != "audit_log" {
            rows.retain(|row| !row.to_string().contains(&mark));
            continue;
        }
        for row in rows {
            if row["actor_user_id"] == Value::String(id(letter, 1).to_string()) {
                for name in ["actor_user_id", "session_id", "request_id"] {
                    row[name] = Value::Null;
                }
            }
        }
    }
    let mut after = after.clone();
    let entries = after.get_mut("audit_log").unwrap();
    let own = Value::String(entry_of(letter).to_string());
    let position = entries.iter().position(|row| row["id"] == own);
    let entry = entries.remove(position.unwrap());
    assert_eq!(entry["action"], "ACCOUNT_DELETED");
    for name in ["actor_user_id", "session_id", "request_id"] {
        assert_eq!(entry[name], Value::Null);
    }
    assert_eq!(after, expected);
}

/// The adapter behind a line that can fail.
struct Remote {
    relay: Relay,
    database: Database,
    deletion: PostgresDeletion,
}

impl Remote {
    async fn new(pool: &PgPool, limits: AccountLimits) -> Self {
        let access = Access::new(pool);
        let relay = Relay::to(&access.port.to_string());
        let database = access.connect_at(relay.port.parse().unwrap()).await;
        Self {
            deletion: database.user_deletion(limits),
            relay,
            database,
        }
    }
}

/// Keeps the account of a user locked, like an order.
async fn lock_account(pool: &PgPool, letter: char) -> Transaction<'static, Postgres> {
    let mut transaction = pool.begin().await.unwrap();
    let lock = "SELECT id FROM accounts WHERE id = $1 FOR UPDATE";
    let lock = sqlx::query(lock).bind(id(letter, 1));
    lock.execute(&mut *transaction).await.unwrap();
    transaction
}

/// Fails if it does not happen within ten seconds.
async fn until(mut is_so: impl AsyncFnMut() -> bool) {
    for _ in 0..1_000 {
        if is_so().await {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("it did not happen");
}

/// How many sessions of the server wait for a lock in this database. PostgreSQL tells it only to
/// the role itself, and shows nothing to the owner of the tables.
async fn waiting(server: &PgPool) -> usize {
    let waiting = "SELECT pid::text FROM pg_stat_activity
                   WHERE datname = current_database() AND usename = 'bullion_app'
                         AND wait_event_type = 'Lock'";
    column(server, waiting).await.len()
}

/// How many sessions of the server have a transaction in this database, except for the one that
/// asks. Also only for the role itself.
async fn open(server: &PgPool) -> usize {
    let open = "SELECT pid::text FROM pg_stat_activity
                WHERE datname = current_database() AND usename = 'bullion_app'
                      AND xact_start IS NOT NULL AND pid <> pg_backend_pid()";
    column(server, open).await.len()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_adapter_deletes_one_user_from_every_table(pool: PgPool) {
    store(&pool, &['a', 'b']).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(AccountLimits::default());
    let before = dump(&pool).await;
    let now = SystemClock.now();
    assert_eq!(delete_at(&deletion, 'a', now).await, DELETED);
    let after = dump(&pool).await;
    assert_deleted(&before, &after, 'a');
    // The time of the order, not that of PostgreSQL. It keeps microseconds.
    let stored = "SELECT created_at FROM audit_log WHERE id = $1";
    let stored: OffsetDateTime = sqlx::query_scalar(stored)
        .bind(entry_of('a'))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!((stored - now).abs() < time::Duration::microseconds(1));

    assert_eq!(delete(&deletion, 'a').await, UNKNOWN_USER);
    assert_eq!(dump(&pool).await, after);
    assert_eq!(delete(&deletion, 'b').await, DELETED);
    assert_deleted(&after, &dump(&pool).await, 'b');
    database.close().await;
}

/// The two cases look the same to the adapter, and only the tables tell them apart.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_commit_that_is_lost_leaves_the_outcome_unknown(pool: PgPool) {
    store(&pool, &['a', 'b', 'c']).await;
    let remote = Remote::new(&pool, LIMITS).await;
    for (letter, line, is_deleted) in [
        ('a', Line::LosesCommit, false),
        ('b', Line::LosesAnswer, true),
    ] {
        let before = dump(&pool).await;
        remote.relay.set(line);
        let answer = delete(&remote.deletion, letter).await;
        assert_eq!(answer, OUTCOME_UNKNOWN, "{line:?}");
        assert_eq!(remote.relay.line(), Line::Closed, "{line:?}");
        // From here on, a second attempt of the adapter would succeed.
        remote.relay.set(Line::Works);
        sleep(A_WHILE).await;
        let after = dump(&pool).await;
        if is_deleted {
            assert_deleted(&before, &after, letter);
        } else {
            assert_eq!(after, before);
        }
        let expected = if is_deleted { UNKNOWN_USER } else { DELETED };
        assert_eq!(delete(&remote.deletion, letter).await, expected, "{line:?}");
    }

    // No answer at all, not even an error.
    let limits = AccountLimits {
        answer: Duration::from_secs(1),
        ..LIMITS
    };
    let silent = Remote::new(&pool, limits).await;
    let before = dump(&pool).await;
    silent.relay.set(Line::HoldsAnswer);
    let start = Instant::now();
    assert_eq!(delete(&silent.deletion, 'c').await, OUTCOME_UNKNOWN);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(silent.relay.line(), Line::Held);
    assert_deleted(&before, &dump(&pool).await, 'c');
    silent.relay.set(Line::Works);
    assert_eq!(delete(&silent.deletion, 'c').await, UNKNOWN_USER);
    silent.database.close().await;
    remote.database.close().await;
}

/// PostgreSQL refuses the COMMIT itself, so it is certain that nothing was stored.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_refused_commit_deletes_nothing(pool: PgPool) {
    store(&pool, &['a']).await;
    let refuse = "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql
                  AS $$ BEGIN RAISE EXCEPTION 'planned' USING ERRCODE = '40001'; END $$;
                  CREATE CONSTRAINT TRIGGER refuse AFTER INSERT ON audit_log
                  DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION refuse()";
    run(&pool, refuse).await.unwrap();
    let before = dump(&pool).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(LIMITS);
    assert_eq!(delete(&deletion, 'a').await, UNAVAILABLE);
    assert_eq!(dump(&pool).await, before);
    run(&pool, "DROP TRIGGER refuse ON audit_log")
        .await
        .unwrap();
    assert_eq!(delete(&deletion, 'a').await, DELETED);
    database.close().await;
}

/// The connection fails while the function runs. It waits for the account, which is locked.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_connection_lost_during_the_deletion_deletes_nothing(pool: PgPool) {
    store(&pool, &['a']).await;
    let before = dump(&pool).await;
    // The lock is free before PostgreSQL gives up, so that the function goes on.
    let limits = AccountLimits {
        lock: Duration::from_secs(8),
        answer: Duration::from_secs(1),
    };
    // Only the role itself may end its sessions.
    let server = Access::new(&pool).as_server(&pool).await;
    for failure in ["closed", "silent", "terminated"] {
        let remote = Remote::new(&pool, limits).await;
        let account = lock_account(&pool, 'a').await;
        let start = Instant::now();
        let deletion = spawn(&remote.deletion, 'a');
        until(async || waiting(&server).await == 1).await;
        match failure {
            "closed" => remote.relay.set(Line::Closed),
            "silent" => remote.relay.set(Line::Silent),
            _ => {
                let terminate = "SELECT pg_terminate_backend(pid, 5000)::text
                                 FROM pg_stat_activity
                                 WHERE datname = current_database()
                                       AND wait_event_type = 'Lock'";
                assert_eq!(column(&server, terminate).await, ["true"]);
            }
        }
        assert_eq!(deletion.await.unwrap(), UNAVAILABLE, "{failure}");
        let waited = start.elapsed();
        assert!(waited < Duration::from_secs(5), "{failure}: {waited:?}");
        account.rollback().await.unwrap();
        remote.relay.set(Line::Closed);
        // The function may still finish, but nobody commits it.
        until(async || open(&server).await == 0).await;
        assert_eq!(dump(&pool).await, before, "{failure}");
        remote.relay.set(Line::Works);
        remote.database.close().await;
    }
    let database = Access::new(&pool).connect().await;
    assert_eq!(delete(&database.user_deletion(LIMITS), 'a').await, DELETED);
    server.close().await;
    database.close().await;
}

/// The client leaves. Once for every connection for transactions and once more, so that one that
/// is not given back would be missed.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_abandoned_deletion_deletes_nothing_and_keeps_nothing(pool: PgPool) {
    store(&pool, &['a', 'b']).await;
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(AccountLimits::default());
    for _ in 0..7 {
        let account = lock_account(&pool, 'a').await;
        let abandoned = spawn(&deletion, 'a');
        until(async || waiting(&server).await == 1).await;
        abandoned.abort();
        assert!(abandoned.await.unwrap_err().is_cancelled());
        account.rollback().await.unwrap();
        until(async || open(&server).await == 0).await;
        assert_eq!(dump(&pool).await, before);
    }
    assert_eq!(delete(&deletion, 'a').await, DELETED);
    database.close().await;

    // It leaves when PostgreSQL has the COMMIT already. That is not undone.
    let remote = Remote::new(&pool, LIMITS).await;
    let before = dump(&pool).await;
    remote.relay.set(Line::HoldsAnswer);
    let abandoned = spawn(&remote.deletion, 'b');
    until(async || remote.relay.line() == Line::Held).await;
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());
    until(async || open(&server).await == 0).await;
    assert_deleted(&before, &dump(&pool).await, 'b');
    remote.relay.set(Line::Works);
    remote.database.close().await;
    server.close().await;
}

/// Counts every attempt, also those that are rolled back, and then fails.
const REFUSE: &str = "
    CREATE SEQUENCE attempts;
    CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
        PERFORM nextval('public.attempts');
        RAISE EXCEPTION 'planned %', OLD.email USING ERRCODE = TG_ARGV[0];
    END $$";

/// A defect and a busy database have different names, and neither is tried twice.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn every_error_of_postgresql_has_the_right_name(pool: PgPool) {
    store(&pool, &['a']).await;
    run(&pool, REFUSE).await.unwrap();
    let before = dump(&pool).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(LIMITS);
    let busy = "PostgreSQL could not be used";
    let refused = "PostgreSQL refused a statement";
    for (attempts, (code, expected, message)) in (1..).zip([
        ("40P01", UNAVAILABLE, busy),
        ("40001", UNAVAILABLE, busy),
        ("53200", UNAVAILABLE, busy),
        ("55P03", UNAVAILABLE, busy),
        ("57014", UNAVAILABLE, busy),
        ("42501", UNAVAILABLE, refused),
        ("XX000", UNAVAILABLE, refused),
        ("P0001", INCONSISTENT, refused),
        ("22001", INCONSISTENT, refused),
        ("22003", INCONSISTENT, refused),
        ("23502", INCONSISTENT, refused),
        ("23503", INCONSISTENT, refused),
        ("23505", INCONSISTENT, refused),
        ("23514", INCONSISTENT, refused),
    ]) {
        let trigger = format!(
            "CREATE TRIGGER refuse BEFORE DELETE ON users
             FOR EACH ROW EXECUTE FUNCTION refuse('{code}')"
        );
        run(&pool, &trigger).await.unwrap();
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        assert_eq!(delete(&deletion, 'a').await, expected, "{code}");
        drop(guard);
        assert_reported(&log.text(), code, message);
        assert_eq!(dump(&pool).await, before, "{code}");
        let made = column(&pool, "SELECT last_value::text FROM attempts").await;
        assert_eq!(made, [attempts.to_string()], "{code}");
        run(&pool, "DROP TRIGGER refuse ON users").await.unwrap();
    }
    assert_eq!(delete(&deletion, 'a').await, DELETED);
    database.close().await;
}

/// One line, with the operation and the reason but without anything about the user or the text of
/// PostgreSQL.
fn assert_reported(text: &str, code: &str, message: &str) {
    assert_eq!(text.matches("message=").count(), 1, "{text}");
    for part in ["operation=\"delete a user\"", code, message] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
    let hash = hash_of('a');
    for secret in [
        "aaaaaaaa",
        "Example.com",
        "argon2id",
        "req_",
        &hash,
        "planned",
        "Key (",
        "DETAIL",
        "delete_user",
        "Failing row",
    ] {
        assert!(!text.contains(secret), "{secret} is in the log: {text}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn data_that_does_not_fit_is_a_defect_and_is_logged(pool: PgPool) {
    store(&pool, &['a']).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(LIMITS);
    let refused = "PostgreSQL refused a statement";
    let unknown = "the function gave an unknown answer";
    let answers = |answer: &str| {
        // Changes something, which must not be stored.
        format!(
            "CREATE OR REPLACE FUNCTION delete_user(
                 p_user uuid, p_session uuid, p_compared text, p_entry uuid, p_now timestamptz
             ) RETURNS text LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
             SET search_path = pg_catalog, pg_temp AS $$ BEGIN
                 UPDATE public.users SET notice_version = 'changed' WHERE id = p_user;
                 RETURN {answer};
             END $$"
        )
    };
    let original = "SELECT pg_get_functiondef('delete_user'::regproc)";
    let original = column(&pool, original).await.remove(0);
    let own = |sql: &str| of('a', sql);
    for (change, undo, expected, parts) in [
        // A later migration has added a table and forgotten the function.
        (
            own(
                "CREATE TABLE notes (user_id uuid CONSTRAINT notes_of_user REFERENCES users);
                 INSERT INTO notes VALUES (id(1))",
            ),
            "DROP TABLE notes".to_owned(),
            INCONSISTENT,
            ("23503", refused),
        ),
        (
            own("CREATE TABLE kept AS SELECT * FROM cash_ledger_entries;
                 CREATE TABLE kept_portfolios AS SELECT * FROM portfolios;
                 CREATE TABLE kept_accounts AS SELECT * FROM accounts;
                 DELETE FROM cash_ledger_entries; DELETE FROM portfolios; DELETE FROM accounts"),
            "INSERT INTO accounts SELECT * FROM kept_accounts;
             INSERT INTO portfolios SELECT * FROM kept_portfolios;
             INSERT INTO cash_ledger_entries SELECT * FROM kept;
             DROP TABLE kept, kept_portfolios, kept_accounts"
                .to_owned(),
            INCONSISTENT,
            ("P0001", refused),
        ),
        (
            "REVOKE EXECUTE ON FUNCTION delete_user FROM bullion_app".to_owned(),
            "GRANT EXECUTE ON FUNCTION delete_user TO bullion_app".to_owned(),
            UNAVAILABLE,
            ("42501", refused),
        ),
        (
            answers("'SOMETHING'"),
            original.clone(),
            INCONSISTENT,
            ("", unknown),
        ),
        (
            answers("NULL"),
            original.clone(),
            INCONSISTENT,
            ("", unknown),
        ),
        (
            // Not exactly the word.
            answers("'deleted'"),
            original.clone(),
            INCONSISTENT,
            ("", unknown),
        ),
    ] {
        run(&pool, &change).await.unwrap();
        let before = dump(&pool).await;
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        let answer = delete(&deletion, 'a').await;
        drop(guard);
        assert_eq!(answer, expected, "{change}: {}", log.text());
        let (code, message) = parts;
        assert_reported(&log.text(), code, message);
        assert!(!log.text().contains("SOMETHING"));
        assert_eq!(dump(&pool).await, before, "{change}");
        run(&pool, &undo).await.unwrap();
    }
    assert_eq!(delete(&deletion, 'a').await, DELETED);
    let left: Option<String> = sqlx::query_scalar(AssertSqlSafe("SELECT id::text FROM users"))
        .fetch_optional(&pool)
        .await
        .unwrap();
    assert_eq!(left, None);
    database.close().await;
}

/// A refusal is not an error, so it leaves no line in the log and no lock.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_refused_deletion_is_silent_and_frees_its_locks(pool: PgPool) {
    store(&pool, &['a']).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(LIMITS);
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    let late = SystemClock.now() + time::Duration::days(2);
    let refused = delete_at(&deletion, 'a', late).await;
    assert_eq!(refused, Ok(Deletion::SessionNotLive));
    assert_eq!(delete(&deletion, 'd').await, UNKNOWN_USER);
    drop(guard);
    assert_eq!(log.text(), "");
    assert_eq!(open(&server).await, 0);
    let everything = "SELECT id FROM accounts FOR UPDATE NOWAIT;
                      SELECT id FROM users FOR UPDATE NOWAIT;
                      SELECT id FROM auth_sessions FOR UPDATE NOWAIT";
    run(&pool, everything).await.unwrap();
    assert_eq!(dump(&pool).await, before);
    server.close().await;
    database.close().await;
}

/// PostgreSQL ends the wait, long before its own limit for a statement or that of the adapter
/// for an answer.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_lock_is_waited_for_as_long_as_the_limit_says(pool: PgPool) {
    store(&pool, &['a']).await;
    let before = dump(&pool).await;
    let database = Access::new(&pool).connect().await;
    let deletion = database.user_deletion(LIMITS);
    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    let account = lock_account(&pool, 'a').await;
    let start = Instant::now();
    assert_eq!(delete(&deletion, 'a').await, UNAVAILABLE);
    let waited = start.elapsed();
    drop(guard);
    assert!(waited >= LIMITS.lock, "{waited:?}");
    assert!(waited < LIMITS.lock * 4, "{waited:?}");
    assert_reported(&log.text(), "55P03", "PostgreSQL could not be used");
    account.rollback().await.unwrap();
    assert_eq!(dump(&pool).await, before);
    assert_eq!(delete(&deletion, 'a').await, DELETED);
    database.close().await;
}

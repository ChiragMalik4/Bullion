//! The functions that remove old records, called with the rights of the server. The clock of
//! PostgreSQL decides what is old.

use std::time::{Duration, Instant};

use domain::policy::{
    CLEAN_UP_BATCH, CODE_LIFETIME, EXPIRED_CODES_KEPT, EXPIRED_SESSIONS_KEPT, USED_TOKENS_KEPT,
    WRONG_CODES_KEPT,
};
use sqlx::{AssertSqlSafe, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::deletion::{STORED, dump, of};
use super::{Access, column, run};

const FUNCTIONS: [&str; 4] = [
    "clean_up_refresh_tokens",
    "clean_up_sessions",
    "clean_up_email_codes",
    "clean_up_wrong_email_codes",
];

/// How long a call may wait for a lock. It must not wait for any.
const LOCK_LIMIT: &str = "SET LOCAL lock_timeout = '500ms'";

/// How long a call may take, whatever the reason.
const CALL_LIMIT: Duration = Duration::from_secs(10);

/// Never waits without a limit: a clean-up that waits for a lock fails here, and PostgreSQL says
/// that this was the reason.
async fn clean_up(server: &PgPool, function: &str) -> usize {
    let call = async {
        let mut transaction = server.begin().await?;
        sqlx::query(LOCK_LIMIT).execute(&mut *transaction).await?;
        let removed: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {function}()")))
            .fetch_one(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(removed)
    };
    let result: Result<i64, sqlx::Error> = tokio::time::timeout(CALL_LIMIT, call)
        .await
        .unwrap_or_else(|_| panic!("{function} did not end within {CALL_LIMIT:?}"));
    match result {
        Ok(removed) => usize::try_from(removed).unwrap(),
        Err(error) => {
            let code = error.as_database_error().and_then(|error| error.code());
            assert_ne!(
                code.as_deref(),
                Some("55P03"),
                "{function} waited for a locked record"
            );
            panic!("{function}: {error}")
        }
    }
}

/// A record of user `a` for each number from 1 to `$1`, each a second older than the one before,
/// starting at `$2`. The sessions have a live token each.
fn insert_many(function: &str) -> String {
    let insert = match function {
        "clean_up_refresh_tokens" => {
            "INSERT INTO refresh_tokens
             SELECT gen_random_uuid(), id(1), sha256(gen_random_uuid()::text::bytea),
                    '2020-01-01', $2 - n * interval '1 s' FROM generate_series(1, $1) n"
        }
        "clean_up_sessions" => {
            "WITH s AS (INSERT INTO auth_sessions
                 SELECT gen_random_uuid(), id(1), '2020-01-01', $2 - n * interval '1 s', NULL,
                        '2020-01-01', NULL, NULL FROM generate_series(1, $1) n RETURNING id)
             INSERT INTO refresh_tokens
             SELECT gen_random_uuid(), id, sha256(id::text::bytea), '2020-01-01', NULL FROM s"
        }
        "clean_up_email_codes" => {
            "INSERT INTO email_codes
             SELECT gen_random_uuid(), id(1), 'VERIFY_EMAIL', sha256('x'), $2 - n * interval '1 s',
                    now() FROM generate_series(1, $1) n"
        }
        _ => {
            "INSERT INTO wrong_email_codes
             SELECT gen_random_uuid(), id(1), 'VERIFY_EMAIL', $2 - n * interval '1 s'
             FROM generate_series(1, $1) n"
        }
    };
    of('a', insert)
}

async fn add(pool: &PgPool, function: &str, count: i64, newest: OffsetDateTime) {
    let insert = insert_many(function);
    let insert = sqlx::query(AssertSqlSafe(insert)).bind(count).bind(newest);
    insert.execute(pool).await.unwrap();
}

/// Longer ago than every period.
async fn long_ago(pool: &PgPool) -> OffsetDateTime {
    let time = "SELECT now() - interval '60 days'";
    sqlx::query_scalar(time).fetch_one(pool).await.unwrap()
}

/// The time does not move within a transaction, so the boundary itself can be tested. The
/// periods are those of `domain`: if the two places differ, this fails.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_record_goes_a_microsecond_after_its_period(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let microsecond = time::Duration::microseconds(1);
    for (function, table, kept, insert) in [
        (
            "clean_up_refresh_tokens",
            "refresh_tokens",
            USED_TOKENS_KEPT,
            "INSERT INTO refresh_tokens VALUES ($1, id(1), sha256($1::text::bytea), '2020-01-01', $2)",
        ),
        (
            "clean_up_sessions",
            "auth_sessions",
            EXPIRED_SESSIONS_KEPT,
            "INSERT INTO auth_sessions
             VALUES ($1, id(1), '2020-01-01', $2, NULL, '2020-01-01', NULL, NULL)",
        ),
        (
            "clean_up_email_codes",
            "email_codes",
            CODE_LIFETIME + EXPIRED_CODES_KEPT,
            "INSERT INTO email_codes VALUES ($1, id(1), 'VERIFY_EMAIL', sha256('x'), $2, now())",
        ),
        (
            "clean_up_wrong_email_codes",
            "wrong_email_codes",
            WRONG_CODES_KEPT,
            "INSERT INTO wrong_email_codes VALUES ($1, id(1), 'VERIFY_EMAIL', $2)",
        ),
    ] {
        let mut transaction = pool.begin().await.unwrap();
        let now: OffsetDateTime = sqlx::query_scalar("SELECT now()")
            .fetch_one(&mut *transaction)
            .await
            .unwrap();
        let rows = format!("SELECT id FROM {table} ORDER BY id");
        let mut expected: Vec<Uuid> = sqlx::query_scalar(AssertSqlSafe(rows.clone()))
            .fetch_all(&mut *transaction)
            .await
            .unwrap();
        for (time, stays) in [
            (now - kept - microsecond, false),
            (now - kept, true),
            (now - kept + microsecond, true),
        ] {
            let id: Uuid = sqlx::query_scalar("SELECT gen_random_uuid()")
                .fetch_one(&mut *transaction)
                .await
                .unwrap();
            let insert = sqlx::query(AssertSqlSafe(of('a', insert)))
                .bind(id)
                .bind(time);
            insert.execute(&mut *transaction).await.unwrap();
            if stays {
                expected.push(id);
            }
        }
        expected.sort_unstable();
        let removed: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {function}()")))
            .fetch_one(&mut *transaction)
            .await
            .unwrap();
        assert_eq!(removed, 1, "{function}");
        let left: Vec<Uuid> = sqlx::query_scalar(AssertSqlSafe(rows))
            .fetch_all(&mut *transaction)
            .await
            .unwrap();
        assert_eq!(left, expected, "{function}");
        transaction.rollback().await.unwrap();
    }
}

/// Everything that a user needs or that counts for a limit, however long the server has not
/// been started.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn nothing_that_is_still_valid_or_counts_is_removed(pool: PgPool) {
    for letter in ['a', 'b'] {
        run(&pool, &of(letter, STORED)).await.unwrap();
    }
    // What counts for a day, the last token of a session that ends today, and a used one that
    // is still recognised.
    let recent = "
        UPDATE email_codes SET created_at = now() - interval '24 hours';
        UPDATE wrong_email_codes SET attempted_at = now() - interval '24 hours';
        UPDATE auth_sessions SET created_at = now() - interval '90 days',
            last_used_at = now() - interval '30 days', expires_at = now() + interval '1 s';
        UPDATE refresh_tokens SET issued_at = now() - interval '90 days';
        UPDATE refresh_tokens SET used_at = now() - interval '29 days' WHERE used_at IS NOT NULL";
    run(&pool, recent).await.unwrap();
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    for function in FUNCTIONS {
        assert_eq!(clean_up(&server, function).await, 0, "{function}");
    }
    assert_eq!(dump(&pool).await, before);
    server.close().await;
}

/// Each batch is limited, begins with the oldest, and a later one goes on where it stopped.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_batch_is_limited_and_the_next_one_goes_on(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    let long_ago = long_ago(&pool).await;
    for function in FUNCTIONS {
        let before = dump(&pool).await;
        let count = CLEAN_UP_BATCH + 1;
        add(&pool, function, i64::try_from(count).unwrap(), long_ago).await;
        assert_eq!(
            clean_up(&server, function).await,
            CLEAN_UP_BATCH,
            "{function}"
        );
        // The youngest is left.
        let left = "
            SELECT (SELECT count(*) FROM refresh_tokens WHERE used_at < now() - interval '50 days')
                 + (SELECT count(*) FROM auth_sessions WHERE expires_at < now() - interval '50 days')
                 + (SELECT count(*) FROM email_codes WHERE created_at < now() - interval '50 days')
                 + (SELECT count(*) FROM wrong_email_codes
                    WHERE attempted_at < now() - interval '50 days')
                 || ' ' ||
                   (SELECT count(*) FROM refresh_tokens WHERE used_at = $1 - interval '1 s')
                 + (SELECT count(*) FROM auth_sessions WHERE expires_at = $1 - interval '1 s')
                 + (SELECT count(*) FROM email_codes WHERE created_at = $1 - interval '1 s')
                 + (SELECT count(*) FROM wrong_email_codes
                    WHERE attempted_at = $1 - interval '1 s')";
        let left: String = sqlx::query_scalar(left)
            .bind(long_ago)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, "1 1", "{function}");
        assert_eq!(clean_up(&server, function).await, 1, "{function}");
        assert_eq!(clean_up(&server, function).await, 0, "{function}");
        assert_eq!(dump(&pool).await, before, "{function}");
    }
    server.close().await;
}

/// A session waits until its used tokens are gone. Then it takes its last token along.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_session_goes_only_without_used_tokens(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let old = "UPDATE auth_sessions SET created_at = now() - interval '90 days',
                   last_used_at = now() - interval '60 days',
                   expires_at = now() - interval '30 days' WHERE id = id(1)";
    run(&pool, &of('a', old)).await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    // Its used token is young, which cannot happen while the clocks are right.
    assert_eq!(clean_up(&server, "clean_up_sessions").await, 0);
    let used = "UPDATE refresh_tokens SET used_at = now() - interval '60 days' WHERE id = id(2)";
    run(&pool, &of('a', used)).await.unwrap();
    assert_eq!(clean_up(&server, "clean_up_sessions").await, 0);
    assert_eq!(clean_up(&server, "clean_up_refresh_tokens").await, 1);
    assert_eq!(clean_up(&server, "clean_up_sessions").await, 1);
    server.close().await;
    let left = "SELECT 'session ' || right(id::text, 1) FROM auth_sessions
                UNION ALL SELECT 'token ' || right(id::text, 1) FROM refresh_tokens";
    assert_eq!(column(&pool, left).await, ["session 2", "token 3"]);
}

/// Neither a request nor a second server makes the clean-up wait.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_locked_record_is_left_for_the_next_run(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    let long_ago = long_ago(&pool).await;
    for (function, oldest) in FUNCTIONS.into_iter().zip([
        "SELECT 1 FROM refresh_tokens WHERE used_at IS NOT NULL ORDER BY used_at LIMIT 1 FOR UPDATE",
        "SELECT 1 FROM auth_sessions ORDER BY expires_at LIMIT 1 FOR UPDATE",
        "SELECT 1 FROM email_codes ORDER BY created_at LIMIT 1 FOR UPDATE",
        "SELECT 1 FROM wrong_email_codes ORDER BY attempted_at LIMIT 1 FOR UPDATE",
    ]) {
        add(&pool, function, 3, long_ago).await;
        let mut holder = pool.begin().await.unwrap();
        sqlx::query(oldest).execute(&mut *holder).await.unwrap();
        let start = Instant::now();
        assert_eq!(clean_up(&server, function).await, 2, "{function}");
        assert!(start.elapsed() < Duration::from_secs(1), "{function} waited");
        holder.rollback().await.unwrap();
        assert_eq!(clean_up(&server, function).await, 1, "{function}");
    }
    server.close().await;
}

/// How PostgreSQL would run the statement of the function. It is read from the database, so that
/// it is not a copy.
async fn plan(pool: &PgPool, function: &str) -> String {
    let statement = sqlx::query_scalar("SELECT prosrc FROM pg_proc WHERE proname = $1");
    let statement: String = statement.bind(function).fetch_one(pool).await.unwrap();
    let explain = AssertSqlSafe(format!("EXPLAIN {statement}"));
    let lines: Vec<String> = sqlx::query_scalar(explain).fetch_all(pool).await.unwrap();
    lines.join("\n")
}

/// The plan expects less than 100 ms for each batch. The limit here is wider, for a busy computer.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_batch_is_short_also_in_large_tables(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let long_ago = long_ago(&pool).await;
    for function in FUNCTIONS {
        add(&pool, function, 100_000, long_ago).await;
    }
    let entries = "INSERT INTO audit_log
                   SELECT gen_random_uuid(), user_id, 'SESSION_REVOKED', 'req_x', now(), id
                   FROM auth_sessions";
    run(&pool, entries).await.unwrap();
    run(&pool, "ANALYZE").await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    for function in FUNCTIONS {
        let mut times = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            assert_eq!(clean_up(&server, function).await, CLEAN_UP_BATCH);
            times.push(start.elapsed());
        }
        times.sort_unstable();
        println!(
            "{function}: {:?} (median of 5), {:?} at most",
            times[2], times[4]
        );
        assert!(times[2] < Duration::from_secs(1), "{function}: {times:?}");
    }
    // Each one finds the oldest records with its index and sorts nothing. How PostgreSQL then
    // deletes the 500 is its own choice: here, it may prefer to read the sessions once.
    for (function, index) in [
        ("clean_up_refresh_tokens", "refresh_tokens_used"),
        ("clean_up_sessions", "auth_sessions_by_expiry"),
    ] {
        let plan = plan(&pool, function).await;
        assert!(
            plan.contains(&format!("Index Scan using {index} on")),
            "{function} does not use {index}: {plan}"
        );
        assert!(!plan.contains("Sort"), "{function} sorts: {plan}");
    }
    server.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_indexes_for_removing_records_exist(pool: PgPool) {
    let indexes = "SELECT indexdef FROM pg_indexes WHERE schemaname = 'public' AND indexname IN
                   ('audit_log_of_session', 'refresh_tokens_used', 'auth_sessions_by_expiry')
                   ORDER BY indexname";
    assert_eq!(
        column(&pool, indexes).await,
        [
            "CREATE INDEX audit_log_of_session ON public.audit_log USING btree (session_id) \
             WHERE (session_id IS NOT NULL)",
            "CREATE INDEX auth_sessions_by_expiry ON public.auth_sessions USING btree (expires_at)",
            "CREATE INDEX refresh_tokens_used ON public.refresh_tokens USING btree (used_at) \
             WHERE (used_at IS NOT NULL)",
        ]
    );
}

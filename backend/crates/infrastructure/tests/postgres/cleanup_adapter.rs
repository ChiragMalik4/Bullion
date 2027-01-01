//! The adapter of the clean-up, and a whole run with it: how it ends when something fails. What
//! the functions themselves do is tested in `cleanup`, and the port in `contracts`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use application::ports::{
    CleanUp as _, CleanUpError, Clock as _, NewSession, OldRecords,
    RegistrationUnitOfWorkFactory as _, Rotation, SessionStart, SessionStore as _,
};
use application::test_support::samples::Samples;
use application::{CleanUpReport, CleanUpService, CleanedUp};
use infrastructure::{AccountLimits, Database, PostgresCleanUp, SystemClock, SystemMonotonicClock};
use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use tokio::task::JoinHandle;
use tokio::time::sleep;

use super::contracts::{LIMITS, PostgresHarness};
use super::deletion::{STORED, dump, of};
use super::failures::Log;
use super::relay::{Line, Relay};
use super::{Access, column, run};

type Answer = Result<usize, CleanUpError>;

const UNAVAILABLE: Answer = Err(CleanUpError::Unavailable);
const OUTCOME_UNKNOWN: Answer = Err(CleanUpError::OutcomeUnknown);

const TOKENS: OldRecords = OldRecords::UsedRefreshTokens;
const SESSIONS: OldRecords = OldRecords::ExpiredSessions;
const CODES: OldRecords = OldRecords::EmailCodes;
const WRONG: OldRecords = OldRecords::WrongEmailCodes;
const KINDS: [OldRecords; 4] = [TOKENS, SESSIONS, CODES, WRONG];

/// Long enough for a repeated batch to happen.
const A_WHILE: Duration = Duration::from_millis(500);

const fn function(records: OldRecords) -> &'static str {
    match records {
        TOKENS => "clean_up_refresh_tokens",
        SESSIONS => "clean_up_sessions",
        CODES => "clean_up_email_codes",
        WRONG => "clean_up_wrong_email_codes",
    }
}

/// Records of user `a` that are too old by far. The sessions have a live token each.
async fn add(pool: &PgPool, records: OldRecords, count: usize) {
    let insert = match records {
        TOKENS => {
            "INSERT INTO refresh_tokens
             SELECT gen_random_uuid(), id(1), sha256(gen_random_uuid()::text::bytea),
                    '2020-01-01', now() - interval '60 days' FROM generate_series(1, {n})"
        }
        SESSIONS => {
            "WITH s AS (INSERT INTO auth_sessions
                 SELECT gen_random_uuid(), id(1), '2020-01-01', now() - interval '60 days', NULL,
                        '2020-01-01', NULL, NULL FROM generate_series(1, {n}) RETURNING id)
             INSERT INTO refresh_tokens
             SELECT gen_random_uuid(), id, sha256(id::text::bytea), '2020-01-01', NULL FROM s"
        }
        CODES => {
            "INSERT INTO email_codes
             SELECT gen_random_uuid(), id(1), 'VERIFY_EMAIL', sha256('x'),
                    now() - interval '60 days', now() FROM generate_series(1, {n})"
        }
        WRONG => {
            "INSERT INTO wrong_email_codes
             SELECT gen_random_uuid(), id(1), 'VERIFY_EMAIL', now() - interval '60 days'
             FROM generate_series(1, {n})"
        }
    };
    let insert = of('a', insert).replace("{n}", &count.to_string());
    run(pool, &insert).await.unwrap();
}

/// How many records of each kind are too old by far.
async fn old(pool: &PgPool) -> [i64; 4] {
    let old = "SELECT ARRAY[
        (SELECT count(*) FROM refresh_tokens WHERE used_at < now() - interval '50 days'),
        (SELECT count(*) FROM auth_sessions WHERE expires_at < now() - interval '50 days'),
        (SELECT count(*) FROM email_codes WHERE created_at < now() - interval '50 days'),
        (SELECT count(*) FROM wrong_email_codes WHERE attempted_at < now() - interval '50 days')]";
    let old: Vec<i64> = sqlx::query_scalar(old).fetch_one(pool).await.unwrap();
    old.try_into().unwrap()
}

/// The adapter behind a line that can fail.
struct Remote {
    relay: Relay,
    database: Database,
    clean_up: PostgresCleanUp,
}

impl Remote {
    async fn new(pool: &PgPool) -> Self {
        let access = Access::new(pool);
        let relay = Relay::to(&access.port.to_string());
        let database = access.connect_at(relay.port.parse().unwrap()).await;
        Self {
            clean_up: database.clean_up(LIMITS),
            relay,
            database,
        }
    }
}

async fn whole_run(clean_up: &PostgresCleanUp) -> CleanUpReport {
    let clock = Arc::new(SystemMonotonicClock::start());
    let service = CleanUpService::new(Arc::new(clean_up.clone()), clock);
    service.run().await
}

fn done(records: OldRecords, removed: usize) -> CleanedUp {
    CleanedUp {
        records,
        removed,
        has_failed: false,
        may_be_left: false,
    }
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

/// How many sessions of the server have a transaction in this database, except for the one that
/// asks. PostgreSQL tells it only to the role itself.
async fn open(server: &PgPool) -> usize {
    let open = "SELECT pid::text FROM pg_stat_activity
                WHERE datname = current_database() AND usename = 'bullion_app'
                      AND xact_start IS NOT NULL AND pid <> pg_backend_pid()";
    column(server, open).await.len()
}

/// Makes every batch of this kind wait, until this transaction ends. A locked record would be
/// skipped.
async fn lock_table(pool: &PgPool) -> Transaction<'static, Postgres> {
    let mut transaction = pool.begin().await.unwrap();
    let lock = sqlx::query("LOCK TABLE wrong_email_codes IN ACCESS EXCLUSIVE MODE");
    lock.execute(&mut *transaction).await.unwrap();
    transaction
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn each_kind_has_its_own_function(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let young = dump(&pool).await;
    for (records, count) in KINDS.into_iter().zip([1, 2, 3, 4]) {
        add(&pool, records, count).await;
    }
    let database = Access::new(&pool).connect().await;
    let clean_up = database.clean_up(AccountLimits::default());
    let mut expected = [1, 2, 3, 4];
    for (place, records) in KINDS.into_iter().enumerate() {
        assert_eq!(clean_up.remove_batch(records).await, Ok(place + 1));
        expected[place] = 0;
        assert_eq!(old(&pool).await, expected, "{records:?}");
    }
    assert_eq!(dump(&pool).await, young);
    database.close().await;
}

/// The two cases look the same to the adapter, and only the tables tell them apart. The next
/// batch is right in both.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_lost_commit_leaves_the_outcome_unknown(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let young = dump(&pool).await;
    let remote = Remote::new(&pool).await;
    for (place, records) in KINDS.into_iter().enumerate() {
        for (line, left) in [(Line::LosesCommit, 501), (Line::LosesAnswer, 1)] {
            add(&pool, records, 501).await;
            remote.relay.set(line);
            let log = Log::default();
            let guard = tracing::subscriber::set_default(log.clone());
            let answer = remote.clean_up.remove_batch(records).await;
            drop(guard);
            assert_eq!(answer, OUTCOME_UNKNOWN, "{records:?} {line:?}");
            // The commit and nothing after it: a second attempt would fail on the closed line.
            assert_reported(&log.text(), &["operation=\"commit\""]);
            assert_eq!(remote.relay.line(), Line::Closed);
            // From here on, a second attempt of the adapter would succeed.
            remote.relay.set(Line::Works);
            sleep(A_WHILE).await;
            let mut expected = [0; 4];
            expected[place] = left;
            assert_eq!(old(&pool).await, expected, "{records:?} {line:?}");

            let report = whole_run(&remote.clean_up).await;
            let removed = report.kinds.map(|kind| kind.removed);
            expected[place] = 0;
            assert_eq!(removed[place], usize::try_from(left).unwrap());
            assert!(report.kinds.iter().all(|kind| !kind.has_failed));
            assert_eq!(old(&pool).await, expected);
            assert_eq!(dump(&pool).await, young, "{records:?} {line:?}");
        }
    }
    remote.database.close().await;
}

/// One line, with the operation and the reason but without anything about a user or the text of
/// PostgreSQL.
fn assert_reported(text: &str, parts: &[&str]) {
    assert_eq!(text.matches("message=").count(), 1, "{text}");
    for part in parts {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
    for secret in ["aaaaaaaa", "Example.com", "planned", "clean_up_", "DETAIL"] {
        assert!(!text.contains(secret), "{secret} is in the log: {text}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_refused_batch_removes_nothing_and_is_logged(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    for records in KINDS {
        add(&pool, records, 3).await;
    }
    let before = dump(&pool).await;
    let database = Access::new(&pool).connect().await;
    let clean_up = database.clean_up(LIMITS);
    let busy = "PostgreSQL could not be used";
    let refused = "PostgreSQL refused a statement";
    let unknown = "the function gave an unknown answer";
    let refuse = "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS
                  $$ BEGIN RAISE EXCEPTION 'planned aaaaaaaa' USING ERRCODE = TG_ARGV[0]; END $$";
    run(&pool, refuse).await.unwrap();
    for (records, table, operation) in [
        (TOKENS, "refresh_tokens", "remove used refresh tokens"),
        (SESSIONS, "auth_sessions", "remove expired sessions"),
        (CODES, "email_codes", "remove old email codes"),
        (WRONG, "wrong_email_codes", "remove old wrong attempts"),
    ] {
        let function = function(records);
        let original = format!("SELECT pg_get_functiondef('{function}'::regproc)");
        let original = sqlx::query_scalar(AssertSqlSafe(original));
        let original: String = original.fetch_one(&pool).await.unwrap();
        let trigger = |when: &str, code: &str| {
            format!(
                "CREATE CONSTRAINT TRIGGER refuse AFTER DELETE ON {table} {when}
                 FOR EACH ROW EXECUTE FUNCTION refuse('{code}')"
            )
        };
        let answers = |answer: &str| {
            format!(
                "CREATE OR REPLACE FUNCTION {function}() RETURNS bigint LANGUAGE sql
                 SECURITY DEFINER SET search_path = pg_catalog, pg_temp
                 AS $$ DELETE FROM public.{table}; SELECT {answer}::bigint $$"
            )
        };
        let remove = format!("DROP TRIGGER refuse ON {table}");
        for (change, undo, operation, parts) in [
            // The statement is refused.
            (trigger("", "40P01"), &remove, operation, ["40P01", busy]),
            (trigger("", "57014"), &remove, operation, ["57014", busy]),
            (trigger("", "23503"), &remove, operation, ["23503", refused]),
            // The commit is refused, so it is certain that nothing was removed.
            (
                trigger("DEFERRABLE INITIALLY DEFERRED", "40001"),
                &remove,
                "commit",
                ["40001", busy],
            ),
            (
                format!("REVOKE EXECUTE ON FUNCTION {function} FROM bullion_app"),
                &format!("GRANT EXECUTE ON FUNCTION {function} TO bullion_app"),
                operation,
                ["42501", refused],
            ),
            (answers("NULL"), &original, operation, [unknown, ""]),
            (answers("-1"), &original, operation, [unknown, ""]),
        ] {
            run(&pool, &change).await.unwrap();
            let log = Log::default();
            let guard = tracing::subscriber::set_default(log.clone());
            let answer = clean_up.remove_batch(records).await;
            drop(guard);
            assert_eq!(answer, UNAVAILABLE, "{change}: {}", log.text());
            assert_reported(&log.text(), &[operation, parts[0], parts[1]]);
            run(&pool, undo).await.unwrap();
            assert_eq!(dump(&pool).await, before, "{change}");
        }
    }
    let report = whole_run(&clean_up).await;
    assert_eq!(report.kinds, KINDS.map(|records| done(records, 3)));
    database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn without_a_free_connection_the_batch_fails_in_time(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    add(&pool, WRONG, 1).await;
    let database = Access::new(&pool).connect().await;
    let accounts = database.accounts(LIMITS);
    let mut open = Vec::new();
    for _ in 0..6 {
        open.push(accounts.begin().await.unwrap());
    }
    let clean_up = database.clean_up(LIMITS);
    let start = Instant::now();
    assert_eq!(clean_up.remove_batch(WRONG).await, UNAVAILABLE);
    let waited = start.elapsed();
    assert!(waited > Duration::from_millis(2_900), "{waited:?}");
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    for transaction in open {
        transaction.rollback().await.unwrap();
    }
    assert_eq!(clean_up.remove_batch(WRONG).await, Ok(1));
    database.close().await;
}

fn spawn(clean_up: &PostgresCleanUp) -> JoinHandle<Answer> {
    let clean_up = clean_up.clone();
    tokio::spawn(async move { clean_up.remove_batch(WRONG).await })
}

/// The server stops. Once for every connection for transactions and once more, so that one that
/// is not given back would be missed.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_abandoned_batch_removes_nothing_and_keeps_nothing(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    add(&pool, WRONG, 3).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let database = Access::new(&pool).connect().await;
    let clean_up = database.clean_up(AccountLimits::default());
    let waiting = "SELECT pid::text FROM pg_locks
                   WHERE relation = 'wrong_email_codes'::regclass AND NOT granted";
    for _ in 0..7 {
        let table = lock_table(&pool).await;
        let abandoned = spawn(&clean_up);
        until(async || column(&pool, waiting).await.len() == 1).await;
        abandoned.abort();
        assert!(abandoned.await.unwrap_err().is_cancelled());
        table.rollback().await.unwrap();
        until(async || open(&server).await == 0).await;
        assert_eq!(old(&pool).await, [0, 0, 0, 3]);
    }
    assert_eq!(clean_up.remove_batch(WRONG).await, Ok(3));
    server.close().await;
    database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_run_cleans_up_every_kind_that_works(pool: PgPool) {
    run(&pool, &of('a', STORED)).await.unwrap();
    let young = dump(&pool).await;
    let database = Access::new(&pool).connect().await;
    let clean_up = database.clean_up(AccountLimits::default());
    let counts = [1_001, 501, 500, 1];
    for (records, count) in KINDS.into_iter().zip(counts) {
        add(&pool, records, count).await;
    }
    let mut place = 0;
    let all = KINDS.map(|records| {
        place += 1;
        done(records, counts[place - 1])
    });
    assert_eq!(whole_run(&clean_up).await.kinds, all);
    assert_eq!(dump(&pool).await, young);

    for (broken, records) in KINDS.into_iter().enumerate() {
        for kind in KINDS {
            add(&pool, kind, 2).await;
        }
        let function = function(records);
        let revoke = format!("REVOKE EXECUTE ON FUNCTION {function} FROM bullion_app");
        run(&pool, &revoke).await.unwrap();
        let mut expected = KINDS.map(|kind| done(kind, 2));
        expected[broken].removed = 0;
        expected[broken].has_failed = true;
        assert_eq!(whole_run(&clean_up).await.kinds, expected);
        let mut left = [0; 4];
        left[broken] = 2;
        assert_eq!(old(&pool).await, left);
        let grant = format!("GRANT EXECUTE ON FUNCTION {function} TO bullion_app");
        run(&pool, &grant).await.unwrap();
        // The next run finds what this one has left.
        let mut expected = KINDS.map(|kind| done(kind, 0));
        expected[broken].removed = 2;
        assert_eq!(whole_run(&clean_up).await.kinds, expected);
        assert_eq!(dump(&pool).await, young);
    }
    database.close().await;
}

/// A session with thousands of used tokens, and users who sign in meanwhile.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn users_notice_nothing_of_a_long_run(pool: PgPool) {
    let h = PostgresHarness::new(pool.clone()).await;
    run(&pool, &of('a', STORED)).await.unwrap();
    for records in KINDS {
        add(&pool, records, 10_000).await;
    }
    let clean_up = h.database.clean_up(AccountLimits::default());
    let cleaning = tokio::spawn(async move { whole_run(&clean_up).await });
    let samples = Samples::default();
    let store = h.database.sessions(AccountLimits::default());
    let mut during = 0;
    while !cleaning.is_finished() {
        let user = samples.new_user(&format!("user{during}@example.com"));
        let mut tx = h.accounts.begin().await.unwrap();
        tx.new_user().insert_user(&user).await.unwrap();
        tx.commit().await.unwrap();
        // Of today, so that it is not old itself.
        let first = NewSession {
            created_at: SystemClock.now(),
            expires_at: SystemClock.now() + time::Duration::days(30),
            ..samples.session()
        };
        let next = samples.session();
        let started = store.start(user.id, &user.password_hash, &first).await;
        assert_eq!(started, Ok(SessionStart::Started));
        let mut tx = store
            .lock_by_token(&first.refresh_token_hash)
            .await
            .unwrap()
            .unwrap();
        let rotation = Rotation {
            token_id: next.refresh_token_id,
            token_hash: next.refresh_token_hash,
            issued_at: first.created_at,
            last_used_at: first.created_at,
            expires_at: first.expires_at,
        };
        tx.rotate(&rotation).await.unwrap();
        tx.commit().await.unwrap();
        during += 1;
    }
    assert!(during > 5, "only {during} users during the run");
    let report = cleaning.await.unwrap();
    assert!(report.kinds.iter().all(|kind| !kind.has_failed));
    assert!(report.kinds.iter().all(|kind| kind.removed == 10_000));
    h.database.close().await;
}

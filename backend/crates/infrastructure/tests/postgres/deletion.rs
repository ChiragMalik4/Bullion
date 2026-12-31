//! The function that deletes a user, called with the rights of the server and while others
//! change the same user. What is stored is always read from the tables by their owner.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use application::ports::{Clock as _, SessionStart, SessionStore as _};
use application::test_support::samples::PREPARED_HASH;
use application::{Caller, SessionError};
use domain::CodePurpose::{ResetPassword, VerifyEmail};
use domain::policy::SESSION_LIFETIME;
use domain::{RefreshToken, SessionId};
use infrastructure::{AccountLimits, SystemClock};
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::codes::{Setup, User, prepared};
use super::sessions::new_session;
use super::{Access, FORBIDDEN, column, run};

// What is stored

/// Every row of every table, whatever tables there are.
pub type Dump = BTreeMap<String, Vec<Value>>;

pub async fn dump(pool: &PgPool) -> Dump {
    let tables = "SELECT tablename::text FROM pg_tables WHERE schemaname = 'public' ORDER BY 1";
    let mut dump = Dump::new();
    for table in column(pool, tables).await {
        let rows = format!("SELECT to_jsonb(t)::text FROM {table} t ORDER BY 1");
        let rows: Vec<String> = sqlx::query_scalar(AssertSqlSafe(rows))
            .fetch_all(pool)
            .await
            .unwrap();
        let rows = rows.iter().map(|row| serde_json::from_str(row).unwrap());
        dump.insert(table, rows.collect());
    }
    dump
}

/// SQL in which `id(1)` and `hash(1)` belong to one user, who is known by a letter.
pub fn of(letter: char, sql: &str) -> String {
    let mut sql = sql.replace("{letter}", &String::from(letter).repeat(8));
    for number in 1..=9 {
        let id = String::from(letter).repeat(8);
        let id = format!("'{id}-0000-7000-8000-00000000000{number}'::uuid");
        sql = sql.replace(&format!("id({number})"), &id);
        let hash = format!("decode(repeat('{letter}{number}', 32), 'hex')");
        sql = sql.replace(&format!("hash({number})"), &hash);
    }
    sql
}

pub fn id(letter: char, number: u8) -> Uuid {
    let letters = String::from(letter).repeat(8);
    let id = format!("{letters}-0000-7000-8000-00000000000{number}");
    Uuid::parse_str(&id).unwrap()
}

/// One user with a value in every column of every table of users. The first session is live, the
/// second has ended. The times of the audit log are found nowhere else.
pub const STORED: &str = "
    INSERT INTO users VALUES
        (id(1), '{letter}@Example.com', now(), '$argon2id${letter}', 'Name {letter}', now(),
         'draft-{letter}', now(), now());
    INSERT INTO auth_sessions VALUES
        (id(1), id(1), now(), now() + interval '1 day', 'Phone {letter}', now(), NULL, NULL),
        (id(2), id(1), now(), now() + interval '1 day', NULL, now(), now(), 'LOGOUT');
    INSERT INTO refresh_tokens VALUES
        (id(1), id(1), hash(1), now(), NULL), (id(2), id(1), hash(2), now(), now()),
        (id(3), id(2), hash(3), now(), NULL);
    INSERT INTO watchlists VALUES (id(1), id(1), 'List {letter}', 0, true, now());
    INSERT INTO email_codes VALUES
        (id(1), id(1), 'VERIFY_EMAIL', hash(1), now(), now()),
        (id(2), id(1), 'RESET_PASSWORD', hash(2), now(), NULL);
    INSERT INTO wrong_email_codes VALUES (id(1), id(1), 'VERIFY_EMAIL', now());
    INSERT INTO accounts VALUES (id(1), id(1), 'PAPER', now());
    INSERT INTO portfolios VALUES
        (id(1), id(1), 'ACTIVE', 100, 100, 0, 0, 0, 1, now(), NULL),
        (id(2), id(1), 'ARCHIVED', 100, 100, 0, 0, 0, 2, now(), now());
    INSERT INTO cash_ledger_entries VALUES
        (id(1), id(1), 'INITIAL_CREDIT', 100, 100, now()),
        (id(2), id(2), 'INITIAL_CREDIT', 100, 100, now());
    INSERT INTO audit_log VALUES
        (id(1), id(1), 'USER_REGISTERED', 'req_1_{letter}', now() + interval '1 s', NULL),
        (id(2), id(1), 'SESSION_REVOKED', 'req_2_{letter}', now() + interval '2 s', id(2)),
        (id(3), id(1), 'EMAIL_VERIFIED', 'req_3_{letter}', now() + interval '3 s', NULL)";

pub fn hash_of(letter: char) -> String {
    format!("$argon2id${}", String::from(letter).repeat(8))
}

async fn store_two(pool: &PgPool) {
    for letter in ['a', 'b'] {
        run(pool, &of(letter, STORED)).await.unwrap();
    }
}

/// What the function answers, or the code with which PostgreSQL refused it.
pub type Answer = Result<String, String>;

/// As the server will call it: one transaction, which waits for a lock for at most three
/// seconds.
pub async fn delete(server: &PgPool, user: Uuid, session: Uuid, hash: &str) -> Answer {
    delete_at(server, user, session, hash, SystemClock.now()).await
}

async fn delete_at(
    server: &PgPool,
    user: Uuid,
    session: Uuid,
    hash: &str,
    now: OffsetDateTime,
) -> Answer {
    let call = async {
        let mut transaction = server.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '3s'")
            .execute(&mut *transaction)
            .await?;
        let answer = "SELECT delete_user($1, $2, $3, gen_random_uuid(), $4)";
        let answer: String = sqlx::query_scalar(answer)
            .bind(user)
            .bind(session)
            .bind(hash)
            .bind(now)
            .fetch_one(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(answer)
    };
    call.await.map_err(|error: sqlx::Error| {
        let error = error.into_database_error().unwrap();
        error.code().unwrap().into_owned()
    })
}

fn ok(answer: &str) -> Answer {
    Ok(answer.to_owned())
}

const OF_USERS: [&str; 9] = [
    "accounts",
    "auth_sessions",
    "cash_ledger_entries",
    "email_codes",
    "portfolios",
    "refresh_tokens",
    "users",
    "watchlists",
    "wrong_email_codes",
];
const OF_NOBODY: [&str; 2] = ["_sqlx_migrations", "market_data_mode"];

fn is_of(letter: char, row: &Value) -> bool {
    row.to_string().contains(&String::from(letter).repeat(8))
}

/// Whoever adds a table must decide here whether it has data of users, and add a value for every
/// column to `STORED`. If it has, the function must delete it (ADR-0007).
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn no_value_of_a_deleted_user_is_left_in_any_table(pool: PgPool) {
    run(
        &pool,
        "INSERT INTO market_data_mode VALUES (true, 'SIMULATED', now())",
    )
    .await
    .unwrap();
    store_two(&pool).await;
    let before = dump(&pool).await;
    let mut known: Vec<_> = [&OF_USERS[..], &OF_NOBODY[..], &["audit_log"]].concat();
    known.sort_unstable();
    let tables: Vec<_> = before.keys().map(String::as_str).collect();
    assert_eq!(tables, known, "a table that this test does not know");
    for table in [&OF_USERS[..], &["audit_log"]].concat() {
        for letter in ['a', 'b'] {
            let rows = before[table].iter().filter(|row| is_of(letter, row));
            let rows: Vec<_> = rows.map(|row| row.as_object().unwrap()).collect();
            for name in rows.first().expect(table).keys() {
                let has_value = rows.iter().any(|row| !row[name].is_null());
                assert!(has_value, "{table}.{name} has no value in this test");
            }
        }
    }

    let server = Access::new(&pool).as_server(&pool).await;
    let deleted = delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
    assert_eq!(deleted, ok("DELETED"));
    server.close().await;

    let mut after = dump(&pool).await;
    let entry = |row: &Value| row["action"] == "ACCOUNT_DELETED";
    let entries = after.get_mut("audit_log").unwrap();
    let position = entries.iter().position(entry).unwrap();
    let last = entries.remove(position);
    let filled = last.as_object().unwrap().iter();
    let filled: Vec<_> = filled.filter(|(_, value)| !value.is_null()).collect();
    let names: Vec<_> = filled.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["action", "created_at", "id"]);
    let mut expected = before.clone();
    for table in OF_USERS {
        expected
            .get_mut(table)
            .unwrap()
            .retain(|row| !is_of('a', row));
    }
    let mut entries = 0;
    for row in expected.get_mut("audit_log").unwrap() {
        if row["actor_user_id"] == Value::String(id('a', 1).to_string()) {
            for name in ["actor_user_id", "session_id", "request_id"] {
                row[name] = Value::Null;
            }
            entries += 1;
        }
    }
    assert_eq!(entries, 3);
    assert_eq!(after, expected);

    // The same once more as text, for a value that is stored somewhere else as well.
    let values = |letter| {
        let mut values = BTreeSet::new();
        for (table, rows) in &before {
            for row in rows.iter().filter(|row| is_of(letter, row)) {
                for (name, value) in row.as_object().unwrap() {
                    let is_kept = table == "audit_log" && ["id", "created_at"].contains(&&**name);
                    if let (Value::String(value), false) = (value, is_kept) {
                        values.insert(value.clone());
                    }
                }
            }
        }
        values
    };
    let text = format!("{after:?}");
    let own: Vec<_> = values('a').difference(&values('b')).cloned().collect();
    assert!(own.len() > 15, "{own:?}");
    for value in own {
        // The ID of an entry is made like the ID of a user in this test only.
        let is_id = Uuid::parse_str(&value).is_ok();
        let rows = after.iter().filter(|(table, _)| *table != "audit_log");
        let text = if is_id {
            format!("{:?}", rows.collect::<Vec<_>>())
        } else {
            text.clone()
        };
        assert!(!text.contains(&value), "{value} is still stored");
    }
}

/// The user, the session and the hash must belong together, and the user needs an account.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn whatever_does_not_fit_together_deletes_nothing(pool: PgPool) {
    store_two(&pool).await;
    let alone = "INSERT INTO users VALUES
                     (id(1), '{letter}@example.com', NULL, '$argon2id${letter}', NULL, now(), 'x',
                      now(), now());
                 INSERT INTO auth_sessions VALUES
                     (id(1), id(1), now(), now() + interval '1 day', NULL, now(), NULL, NULL)";
    run(&pool, &of('c', alone)).await.unwrap();
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let (a, b, c) = (id('a', 1), id('b', 1), id('c', 1));
    let (hash_a, hash_b) = (hash_of('a'), hash_of('b'));
    let end = "SELECT expires_at FROM auth_sessions WHERE id = $1";
    let end: OffsetDateTime = sqlx::query_scalar(end)
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    let now = SystemClock.now();
    for (what, user, session, hash, now, expected) in [
        (
            "session of another user",
            a,
            b,
            &hash_a,
            now,
            ok("SESSION_NOT_LIVE"),
        ),
        (
            "unknown session",
            a,
            id('d', 1),
            &hash_a,
            now,
            ok("SESSION_NOT_LIVE"),
        ),
        (
            "session that ended",
            a,
            id('a', 2),
            &hash_a,
            now,
            ok("SESSION_NOT_LIVE"),
        ),
        (
            "session that expires now",
            a,
            a,
            &hash_a,
            end,
            ok("SESSION_NOT_LIVE"),
        ),
        (
            "hash of another user",
            a,
            a,
            &hash_b,
            now,
            ok("PASSWORD_CHANGED"),
        ),
        (
            "everything of another user",
            a,
            b,
            &hash_b,
            now,
            ok("PASSWORD_CHANGED"),
        ),
        (
            "empty hash",
            a,
            a,
            &String::new(),
            now,
            ok("PASSWORD_CHANGED"),
        ),
        (
            "unknown user",
            id('d', 1),
            a,
            &hash_a,
            now,
            ok("UNKNOWN_USER"),
        ),
        (
            "user without an account",
            c,
            c,
            &hash_of('c'),
            now,
            Err("P0001".to_owned()),
        ),
    ] {
        let answer = delete_at(&server, user, session, hash, now).await;
        assert_eq!(answer, expected, "{what}");
        assert_eq!(dump(&pool).await, before, "{what}");
    }
    let arguments = ["id(1)", "id(1)", "'$argon2id${letter}'", "id(9)", "now()"];
    for missing in 0..arguments.len() {
        let mut arguments = arguments;
        arguments[missing] = "NULL";
        let call = format!("SELECT delete_user({})", arguments.join(", "));
        let answer: Option<String> = sqlx::query_scalar(AssertSqlSafe(of('a', &call)))
            .fetch_one(&server)
            .await
            .unwrap();
        assert_eq!(answer, None, "{call}");
    }
    let used = "SELECT delete_user(id(1), id(1), '$argon2id${letter}', id(1), now())";
    assert_eq!(run(&server, &of('a', used)).await, Err("23505".to_owned()));
    assert_eq!(dump(&pool).await, before);
    // The same values without a mistake, a microsecond before the session expires.
    let last = end - time::Duration::microseconds(1);
    let answer = delete_at(&server, a, a, &hash_a, last).await;
    assert_eq!(answer, ok("DELETED"));
    server.close().await;
}

/// Everything happens in one transaction, the change of the audit log included.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failure_at_any_statement_deletes_nothing(pool: PgPool) {
    store_two(&pool).await;
    let refuse = "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql
                  AS $$ BEGIN RAISE EXCEPTION 'planned' USING ERRCODE = 'XX999'; END $$";
    run(&pool, refuse).await.unwrap();
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    let call = async || delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
    let mut steps: Vec<_> = OF_USERS.iter().map(|table| ("DELETE", *table)).collect();
    steps.extend([("UPDATE", "audit_log"), ("INSERT", "audit_log")]);
    for (event, table) in steps {
        let trigger = format!(
            "CREATE TRIGGER refuse BEFORE {event} ON {table}
             FOR EACH ROW EXECUTE FUNCTION refuse()"
        );
        run(&pool, &trigger).await.unwrap();
        assert_eq!(call().await, Err("XX999".to_owned()), "{event} {table}");
        assert_eq!(dump(&pool).await, before, "{event} {table}");
        let drop = format!("DROP TRIGGER refuse ON {table}");
        run(&pool, &drop).await.unwrap();
    }
    assert_eq!(call().await, ok("DELETED"));
    server.close().await;
}

// The functions

const FUNCTIONS: [&str; 5] = [
    "clean_up_email_codes()",
    "clean_up_refresh_tokens()",
    "clean_up_sessions()",
    "clean_up_wrong_email_codes()",
    "delete_user(uuid,uuid,text,uuid,timestamptz)",
];

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_functions_have_a_safe_form_and_only_the_server_may_call_them(pool: PgPool) {
    let functions = "SELECT concat_ws(' | ', p.oid::regprocedure, p.proowner::regrole,
                                      'definer ' || p.prosecdef,
                                      'volatile ' || p.provolatile::text,
                                      array_to_string(p.proconfig, ' and '))
                     FROM pg_proc p WHERE p.pronamespace = 'public'::regnamespace ORDER BY 1";
    // The clean-up has no parameters: the server can choose neither a time nor a number.
    let expected = [
        "clean_up_email_codes()",
        "clean_up_refresh_tokens()",
        "clean_up_sessions()",
        "clean_up_wrong_email_codes()",
        "delete_user(uuid,uuid,text,uuid,timestamp with time zone)",
    ]
    .map(|name| {
        format!(
            "{name} | bullion_migrator | definer true | volatile v | \
             search_path=pg_catalog, pg_temp"
        )
    });
    assert_eq!(column(&pool, functions).await, expected);
    for function in FUNCTIONS {
        for (role, may) in [
            ("bullion_app", true),
            ("public", false),
            ("pg_monitor", false),
        ] {
            let right = "SELECT has_function_privilege($1, $2, 'EXECUTE')";
            let right: bool = sqlx::query_scalar(right)
                .bind(role)
                .bind(format!("public.{function}"))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(right, may, "{role} {function}");
        }
    }
    let server = Access::new(&pool).as_server(&pool).await;
    for sql in [
        "CREATE OR REPLACE FUNCTION clean_up_sessions() RETURNS bigint LANGUAGE sql AS 'SELECT 1'",
        "ALTER FUNCTION clean_up_sessions() RESET ALL",
        "DROP FUNCTION clean_up_sessions()",
    ] {
        assert_eq!(run(&server, sql).await, Err(FORBIDDEN.to_owned()), "{sql}");
    }
    server.close().await;
}

/// The caller can make temporary tables. A function with the rights of the owner must not take
/// them for the real ones.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn temporary_tables_do_not_mislead_the_functions(pool: PgPool) {
    store_two(&pool).await;
    let old = "UPDATE auth_sessions SET created_at = now() - interval '50 days',
                   last_used_at = now() - interval '49 days',
                   expires_at = now() - interval '19 days' WHERE id = id(2)";
    run(&pool, &of('a', old)).await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    let mut connection = server.acquire().await.unwrap();
    for table in [&OF_USERS[..], &["audit_log"]].concat() {
        let temporary = format!("CREATE TEMPORARY TABLE {table} (id uuid)");
        sqlx::raw_sql(AssertSqlSafe(temporary))
            .execute(&mut *connection)
            .await
            .unwrap();
    }
    let removed: i64 = sqlx::query_scalar("SELECT clean_up_sessions()")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(removed, 1);
    let call = "SELECT delete_user(id(1), id(1), '$argon2id${letter}', id(9), now())";
    let answer: String = sqlx::query_scalar(AssertSqlSafe(of('a', call)))
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(answer, "DELETED");
    drop(connection);
    server.close().await;
    let users = "SELECT left(id::text, 1) FROM public.users";
    assert_eq!(column(&pool, users).await, ["b"]);
}

// Other transactions at the same moment

/// A user with an account and with sessions on three devices, a server, and a second one that
/// only calls the functions.
#[derive(Clone)]
struct Meeting {
    s: Setup,
    server: PgPool,
    now: OffsetDateTime,
}

#[derive(Clone)]
struct Someone {
    user: User,
    /// The device that deletes the account, and another one.
    own: Device,
    other: Device,
    /// Used before, so using it again ends the session of that device.
    used: Device,
    used_other: Device,
    reset: String,
    verify: String,
}

#[derive(Clone)]
struct Device {
    session: SessionId,
    token: RefreshToken,
}

impl Someone {
    fn id(&self) -> Uuid {
        self.user.0.as_uuid()
    }

    fn caller(&self, device: &Device) -> Caller {
        Caller {
            user_id: self.user.0,
            session_id: device.session,
        }
    }
}

impl Meeting {
    async fn new(pool: &PgPool) -> Self {
        let s = Setup::new(pool, AccountLimits::default()).await;
        // The clean-up asks PostgreSQL for the time, so these users live today.
        let now = SystemClock.now();
        let server = Access::new(pool).as_server(pool).await;
        Self { s, server, now }
    }

    async fn close(self) {
        self.server.close().await;
        self.s.database.close().await;
    }

    async fn sign_in(&self, user: User) -> Device {
        let (mut session, token) = new_session(0);
        session.created_at = self.now - time::Duration::minutes(5);
        session.expires_at = session.created_at + SESSION_LIFETIME;
        let store = self.s.database.sessions(AccountLimits::default());
        let started = store.start(user.0, &prepared(), &session).await;
        assert_eq!(started, Ok(SessionStart::Started));
        Device {
            session: session.id,
            token,
        }
    }

    /// Uses the first token of this device.
    async fn used(&self, device: &Device) -> Device {
        let next = self
            .s
            .sessions
            .refresh(device.token.reveal(), "req_first")
            .await;
        Device {
            session: device.session,
            token: next.unwrap().refresh_token,
        }
    }

    async fn someone(&self) -> Someone {
        let s = &self.s;
        let user = s.user().await;
        let account = "WITH a AS (INSERT INTO accounts VALUES
                                      (gen_random_uuid(), $1, 'PAPER', now()) RETURNING id),
                            p AS (INSERT INTO portfolios
                                  SELECT gen_random_uuid(), id, 'ACTIVE', 100, 100, 0, 0, 0, 1, now(),
                                         NULL FROM a RETURNING id)
                       INSERT INTO cash_ledger_entries
                       SELECT gen_random_uuid(), id, 'INITIAL_CREDIT', 100, 100, now() FROM p";
        let account = sqlx::query(account).bind(user.0.as_uuid());
        account.execute(&s.pool).await.unwrap();
        s.clock.set(self.now - time::Duration::minutes(2));
        let reset = s.code(user, ResetPassword).await;
        s.clock.set(self.now - time::Duration::minutes(1));
        let verify = s.code(user, VerifyEmail).await;
        s.clock.set(self.now);
        let (used, used_other) = (self.sign_in(user).await, self.sign_in(user).await);
        Someone {
            own: self.used(&used).await,
            other: self.used(&used_other).await,
            user,
            used,
            used_other,
            reset,
            verify,
        }
    }

    /// One old record of each kind, for the clean-up. The old session has an audit entry.
    async fn add_old_records(&self, someone: &Someone) {
        let old = "
            WITH s AS (
                INSERT INTO auth_sessions
                VALUES (gen_random_uuid(), $1, now() - interval '50 days', now() - interval '19 days',
                        NULL, now() - interval '49 days', NULL, NULL) RETURNING id
            ), t AS (
                INSERT INTO refresh_tokens
                SELECT gen_random_uuid(), id, sha256(id::text::bytea), now() - interval '50 days', NULL
                FROM s
            ), u AS (
                INSERT INTO refresh_tokens
                VALUES (gen_random_uuid(), $2, sha256(gen_random_uuid()::text::bytea),
                        now() - interval '50 days', now() - interval '40 days')
            ), c AS (
                INSERT INTO email_codes
                VALUES (gen_random_uuid(), $1, 'VERIFY_EMAIL', sha256('x'), now() - interval '9 days',
                        now() - interval '9 days')
            ), w AS (
                INSERT INTO wrong_email_codes
                VALUES (gen_random_uuid(), $1, 'VERIFY_EMAIL', now() - interval '9 days')
            )
            INSERT INTO audit_log
            SELECT gen_random_uuid(), $1, 'SESSION_REVOKED', 'req_old', now(), id FROM s";
        let old = sqlx::query(old)
            .bind(someone.id())
            .bind(someone.own.session.as_uuid());
        old.execute(&self.s.pool).await.unwrap();
    }

    async fn delete(&self, someone: &Someone) -> Answer {
        let session = someone.own.session.as_uuid();
        delete(&self.server, someone.id(), session, PREPARED_HASH).await
    }

    async fn clean_up(&self, function: &str) -> Answer {
        let call = async {
            let mut transaction = self.server.begin().await?;
            let limit = sqlx::query("SET LOCAL lock_timeout = '3s'");
            limit.execute(&mut *transaction).await?;
            let removed: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {function}()")))
                .fetch_one(&mut *transaction)
                .await?;
            transaction.commit().await?;
            Ok(removed.to_string())
        };
        call.await.map_err(|error: sqlx::Error| {
            let error = error.into_database_error().unwrap();
            error.code().unwrap().into_owned()
        })
    }

    /// What an order of Phase 7 will do: lock the account, change it, and refer to the user.
    async fn order(&self, someone: &Someone) -> Result<String, sqlx::Error> {
        let mut transaction = self.server.begin().await?;
        let limit = sqlx::query("SET LOCAL lock_timeout = '3s'");
        limit.execute(&mut *transaction).await?;
        let lock = "SELECT id FROM accounts WHERE user_id = $1 FOR UPDATE";
        let account: Option<Uuid> = sqlx::query_scalar(lock)
            .bind(someone.id())
            .fetch_optional(&mut *transaction)
            .await?;
        let Some(account) = account else {
            return Ok("no account".to_owned());
        };
        let change = "UPDATE portfolios SET version = version + 1 WHERE account_id = $1";
        let change = sqlx::query(change).bind(account);
        change.execute(&mut *transaction).await?;
        let entry = "INSERT INTO audit_log (id, actor_user_id, action, request_id, created_at)
                     VALUES (gen_random_uuid(), $1, 'EMAIL_VERIFIED', 'req_order', now())";
        let entry = sqlx::query(entry).bind(someone.id());
        entry.execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok("stored".to_owned())
    }

    /// The address is free as soon as the user is gone.
    async fn register(&self, someone: &Someone) -> Answer {
        let insert = format!(
            "INSERT INTO users (id, email, password_hash, adult_declared_at, notice_version,
                                notice_accepted_at, created_at)
             VALUES (gen_random_uuid(), '{}@EXAMPLE.com', '$argon2id$new', now(), 'x', now(), now())",
            someone.id()
        );
        run(&self.server, &insert)
            .await
            .map(|_| "stored".to_owned())
    }

    async fn act(&self, other: Other, someone: &Someone) -> String {
        let sessions = &self.s.sessions;
        let result = |result: Result<(), SessionError>| format!("{result:?}");
        match other {
            Other::Login => {
                let (mut session, _) = new_session(0);
                session.created_at = self.now;
                session.expires_at = self.now + SESSION_LIFETIME;
                let store = self.s.database.sessions(AccountLimits::default());
                let started = store.start(someone.user.0, &prepared(), &session).await;
                format!("{started:?}")
            }
            Other::Refresh => {
                let tokens = sessions.refresh(someone.own.token.reveal(), "req_x").await;
                result(tokens.map(|_| ()))
            }
            Other::ReuseHere => {
                let tokens = sessions.refresh(someone.used.token.reveal(), "req_x").await;
                result(tokens.map(|_| ()))
            }
            Other::ReuseElsewhere => {
                let tokens = sessions
                    .refresh(someone.used_other.token.reveal(), "req_x")
                    .await;
                result(tokens.map(|_| ()))
            }
            Other::Logout => result(sessions.logout(someone.caller(&someone.own), "req_x").await),
            Other::EndElsewhere => {
                let caller = someone.caller(&someone.own);
                result(sessions.end(caller, someone.other.session, "req_x").await)
            }
            Other::Reset => {
                let entered = self
                    .s
                    .enter(someone.user, ResetPassword, &someone.reset)
                    .await;
                format!("{entered:?}")
            }
            Other::Verify => {
                let caller = someone.caller(&someone.own);
                let code = Some(&*someone.verify);
                let verified = self.s.verification.verify(caller, code, "req_x").await;
                format!("{:?}", verified.map(|_| ()))
            }
            Other::AnotherCode => {
                let caller = someone.caller(&someone.own);
                let sent = self.s.verification.resend(caller, "req_x").await;
                format!("{:?}", sent.map(|_| ()))
            }
            Other::Deletion => format!("{:?}", self.delete(someone).await),
            Other::Registration => format!("{:?}", self.register(someone).await),
            Other::Order => format!("{:?}", self.order(someone).await),
            Other::CleanUp(function) => format!("{:?}", self.clean_up(function).await),
        }
    }

    /// How many connections to this database wait for a lock.
    async fn waiting(&self) -> usize {
        let waiting = "SELECT pid::text FROM pg_locks JOIN pg_stat_activity USING (pid)
                       WHERE datname = current_database() AND NOT granted GROUP BY pid";
        column(&self.s.pool, waiting).await.len()
    }

    /// Waits until this many connections wait. `false` if the task has ended before.
    async fn until_waiting<T>(&self, number: usize, task: &JoinHandle<T>) -> bool {
        let start = Instant::now();
        while self.waiting().await < number {
            if task.is_finished() {
                return false;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "it neither waits nor ends"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        true
    }

    /// Nothing of the user is stored, or they are complete.
    async fn check_stored(&self, someone: &Someone, is_deleted: bool, what: &str) {
        self.s.forget_emails().await;
        let text = format!("{:?}", dump(&self.s.pool).await);
        let values = [
            someone.id(),
            someone.own.session.as_uuid(),
            someone.other.session.as_uuid(),
        ];
        for value in values {
            let is_stored = text.contains(&value.to_string());
            assert_eq!(is_stored, !is_deleted, "{what}: {value}");
        }
        let account = "SELECT count(*) FROM accounts a JOIN portfolios p ON p.account_id = a.id
                       JOIN cash_ledger_entries e ON e.portfolio_id = p.id WHERE a.user_id = $1";
        let account: i64 = sqlx::query_scalar(account)
            .bind(someone.id())
            .fetch_one(&self.s.pool)
            .await
            .unwrap();
        assert_eq!(account, i64::from(!is_deleted), "{what}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Other {
    Login,
    Refresh,
    ReuseHere,
    ReuseElsewhere,
    Logout,
    EndElsewhere,
    Reset,
    Verify,
    AnotherCode,
    Deletion,
    Registration,
    Order,
    CleanUp(&'static str),
}

/// Whoever reaches the trigger waits until the test releases it.
struct Pause {
    table: &'static str,
    holder: Transaction<'static, Postgres>,
}

impl Pause {
    async fn at(pool: &PgPool, event: &str, table: &'static str, when: &str) -> Self {
        let trigger = format!(
            "CREATE OR REPLACE FUNCTION pause() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_catalog.pg_advisory_xact_lock(7); RETURN coalesce(NEW, OLD); END $$;
             CREATE TRIGGER pause BEFORE {event} ON {table} FOR EACH ROW WHEN ({when})
             EXECUTE FUNCTION pause()"
        );
        run(pool, &trigger).await.unwrap();
        let mut holder = pool.begin().await.unwrap();
        let lock = sqlx::query("SELECT pg_advisory_xact_lock(7)");
        lock.execute(&mut *holder).await.unwrap();
        Self { table, holder }
    }

    async fn release(self) {
        self.holder.rollback().await.unwrap();
    }
}

async fn unpause(pool: &PgPool, table: &str) {
    let drop = format!("DROP TRIGGER pause ON {table}");
    run(pool, &drop).await.unwrap();
}

/// The other transaction is stopped in the middle, while it holds its locks and still needs
/// more. The deletion must wait for it, and both must end.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_deletion_waits_for_whoever_was_first(pool: PgPool) {
    let m = Meeting::new(&pool).await;
    let done = "Ok(())";
    for (other, event, table, result, deletion) in [
        (
            Other::Login,
            "INSERT",
            "auth_sessions",
            "Ok(Started)",
            "DELETED",
        ),
        (
            Other::Login,
            "INSERT",
            "refresh_tokens",
            "Ok(Started)",
            "DELETED",
        ),
        (Other::Refresh, "UPDATE", "refresh_tokens", done, "DELETED"),
        (Other::Refresh, "UPDATE", "auth_sessions", done, "DELETED"),
        // They hold a session and need the user for their entry, while the deletion holds the
        // user and needs the session.
        (
            Other::ReuseHere,
            "UPDATE",
            "auth_sessions",
            "Err(Unauthenticated)",
            "SESSION_NOT_LIVE",
        ),
        (
            Other::ReuseHere,
            "INSERT",
            "audit_log",
            "Err(Unauthenticated)",
            "SESSION_NOT_LIVE",
        ),
        (
            Other::ReuseElsewhere,
            "UPDATE",
            "auth_sessions",
            "Err(Unauthenticated)",
            "DELETED",
        ),
        (
            Other::ReuseElsewhere,
            "INSERT",
            "audit_log",
            "Err(Unauthenticated)",
            "DELETED",
        ),
        (
            Other::Logout,
            "UPDATE",
            "auth_sessions",
            done,
            "SESSION_NOT_LIVE",
        ),
        (
            Other::Logout,
            "INSERT",
            "audit_log",
            done,
            "SESSION_NOT_LIVE",
        ),
        (
            Other::EndElsewhere,
            "UPDATE",
            "auth_sessions",
            done,
            "DELETED",
        ),
        (Other::EndElsewhere, "INSERT", "audit_log", done, "DELETED"),
        (Other::Reset, "UPDATE", "users", "Right", "PASSWORD_CHANGED"),
        (
            Other::Reset,
            "UPDATE",
            "auth_sessions",
            "Right",
            "PASSWORD_CHANGED",
        ),
        (
            Other::Reset,
            "INSERT",
            "audit_log",
            "Right",
            "PASSWORD_CHANGED",
        ),
        (Other::Verify, "UPDATE", "users", done, "DELETED"),
        (Other::Verify, "INSERT", "audit_log", done, "DELETED"),
        (Other::AnotherCode, "INSERT", "email_codes", done, "DELETED"),
        (
            Other::Order,
            "UPDATE",
            "portfolios",
            "Ok(\"stored\")",
            "DELETED",
        ),
        (
            Other::Order,
            "INSERT",
            "audit_log",
            "Ok(\"stored\")",
            "DELETED",
        ),
        (
            Other::Deletion,
            "INSERT",
            "audit_log",
            "Ok(\"DELETED\")",
            "UNKNOWN_USER",
        ),
        (
            Other::CleanUp("clean_up_refresh_tokens"),
            "DELETE",
            "refresh_tokens",
            "Ok(\"1\")",
            "DELETED",
        ),
        (
            Other::CleanUp("clean_up_sessions"),
            "DELETE",
            "auth_sessions",
            "Ok(\"1\")",
            "DELETED",
        ),
        // Between the session and its audit entry.
        (
            Other::CleanUp("clean_up_sessions"),
            "UPDATE",
            "audit_log",
            "Ok(\"1\")",
            "DELETED",
        ),
        (
            Other::CleanUp("clean_up_email_codes"),
            "DELETE",
            "email_codes",
            "Ok(\"1\")",
            "DELETED",
        ),
        (
            Other::CleanUp("clean_up_wrong_email_codes"),
            "DELETE",
            "wrong_email_codes",
            "Ok(\"1\")",
            "DELETED",
        ),
    ] {
        let what = format!("{other:?} at {event} {table}");
        let someone = m.someone().await;
        if matches!(other, Other::CleanUp(_)) {
            m.add_old_records(&someone).await;
        }
        let pause = Pause::at(&pool, event, table, "true").await;
        let first = tokio::spawn({
            let (m, someone) = (m.clone(), someone.clone());
            async move { m.act(other, &someone).await }
        });
        assert!(m.until_waiting(1, &first).await, "{what}: it did not stop");
        let second = tokio::spawn({
            let (m, someone) = (m.clone(), someone.clone());
            async move { m.delete(&someone).await }
        });
        assert!(
            m.until_waiting(2, &second).await,
            "{what}: the deletion did not wait"
        );
        assert!(!first.is_finished(), "{what}");
        let table = pause.table;
        pause.release().await;
        assert_eq!(first.await.unwrap(), result, "{what}");
        assert_eq!(second.await.unwrap(), ok(deletion), "{what}");
        unpause(&pool, table).await;
        let is_deleted = ["DELETED", "UNKNOWN_USER"].contains(&deletion);
        m.check_stored(&someone, is_deleted, &what).await;
    }
    m.close().await;
}

/// The deletion has done everything except for its commit.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn whoever_comes_after_a_deletion_finds_nobody(pool: PgPool) {
    let m = Meeting::new(&pool).await;
    // Both are `401 UNAUTHENTICATED` for the client.
    let nobody = "Err(Unauthenticated)";
    let unknown = "Err(UnknownUser)";
    for (other, waits, result) in [
        (Other::Login, true, "Ok(PasswordChanged)"),
        (Other::Refresh, true, nobody),
        (Other::ReuseHere, true, nobody),
        (Other::ReuseElsewhere, true, nobody),
        (Other::Logout, true, "Ok(())"),
        (Other::EndElsewhere, true, nobody),
        (Other::Reset, true, "Wrong"),
        (Other::Verify, true, unknown),
        (Other::AnotherCode, true, unknown),
        (Other::Deletion, true, "Ok(\"UNKNOWN_USER\")"),
        (Other::Registration, true, "Ok(\"stored\")"),
        (Other::Order, true, "Ok(\"no account\")"),
        // They skip what the deletion holds.
        (
            Other::CleanUp("clean_up_refresh_tokens"),
            false,
            "Ok(\"0\")",
        ),
        (Other::CleanUp("clean_up_sessions"), false, "Ok(\"0\")"),
        (Other::CleanUp("clean_up_email_codes"), false, "Ok(\"0\")"),
        (
            Other::CleanUp("clean_up_wrong_email_codes"),
            false,
            "Ok(\"0\")",
        ),
    ] {
        let what = format!("{other:?}");
        let someone = m.someone().await;
        m.add_old_records(&someone).await;
        let last = "NEW.action = 'ACCOUNT_DELETED'";
        let pause = Pause::at(&pool, "INSERT", "audit_log", last).await;
        let first = tokio::spawn({
            let (m, someone) = (m.clone(), someone.clone());
            async move { m.delete(&someone).await }
        });
        assert!(m.until_waiting(1, &first).await, "{what}: it did not stop");
        let second = tokio::spawn({
            let (m, someone) = (m.clone(), someone.clone());
            async move { m.act(other, &someone).await }
        });
        assert_eq!(m.until_waiting(2, &second).await, waits, "{what}");
        pause.release().await;
        assert_eq!(first.await.unwrap(), ok("DELETED"), "{what}");
        assert_eq!(second.await.unwrap(), result, "{what}");
        unpause(&pool, "audit_log").await;
        if other == Other::Registration {
            run(
                &pool,
                "DELETE FROM users WHERE password_hash = '$argon2id$new'",
            )
            .await
            .unwrap();
        }
        m.check_stored(&someone, true, &what).await;
    }
    m.close().await;
}

/// The address belongs to the first user until the deletion is stored.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_address_is_free_only_after_the_deletion(pool: PgPool) {
    let m = Meeting::new(&pool).await;
    let someone = m.someone().await;
    let taken = m.act(Other::Registration, &someone).await;
    assert_eq!(taken, "Err(\"23505\")");
    assert_eq!(m.delete(&someone).await, ok("DELETED"));
    let stored = m.act(Other::Registration, &someone).await;
    assert_eq!(stored, "Ok(\"stored\")");
    m.close().await;
}

/// While somebody else holds one of the locks, the deletion has the ones before it and none of
/// those after it.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_locks_are_taken_in_the_approved_order(pool: PgPool) {
    let m = Meeting::new(&pool).await;
    for held in 0..4 {
        let someone = m.someone().await;
        let mut sessions = [&someone.own, &someone.other].map(|device| device.session.as_uuid());
        sessions.sort_unstable();
        // The second one has ended. It is locked all the same.
        let [first, second] = sessions;
        let end = format!(
            "UPDATE auth_sessions SET revoked_at = now(), revoke_reason = 'LOGOUT'
             WHERE id = '{second}'"
        );
        run(&pool, &end).await.unwrap();
        let locks = [
            format!(
                "SELECT 1 FROM accounts WHERE user_id = '{}' FOR UPDATE",
                someone.id()
            ),
            format!(
                "SELECT 1 FROM users WHERE id = '{}' FOR SHARE",
                someone.id()
            ),
            format!("SELECT 1 FROM auth_sessions WHERE id = '{first}' FOR UPDATE"),
            format!("SELECT 1 FROM auth_sessions WHERE id = '{second}' FOR UPDATE"),
        ];
        let mut holder = pool.begin().await.unwrap();
        let hold = sqlx::raw_sql(AssertSqlSafe(locks[held].clone()));
        hold.execute(&mut *holder).await.unwrap();
        let deletion = tokio::spawn({
            let (m, user) = (m.clone(), someone.id());
            async move { delete(&m.server, user, first, PREPARED_HASH).await }
        });
        assert!(
            m.until_waiting(1, &deletion).await,
            "it does not wait for lock {held}"
        );
        for (number, lock) in locks.iter().enumerate() {
            if number != held {
                let is_free = run(&pool, &format!("{lock} NOWAIT")).await;
                let expected = if number < held {
                    Err("55P03".to_owned())
                } else {
                    Ok(1)
                };
                assert_eq!(is_free, expected, "lock {number} while waiting for {held}");
            }
        }
        // Whoever ends a session refers to the user meanwhile.
        let refer = format!(
            "SELECT 1 FROM users WHERE id = '{}' FOR KEY SHARE NOWAIT",
            someone.id()
        );
        assert_eq!(run(&pool, &refer).await, Ok(1), "while waiting for {held}");
        holder.rollback().await.unwrap();
        assert_eq!(deletion.await.unwrap(), ok("DELETED"));
    }
    m.close().await;
}

/// Everything that can happen to a user at once. A deadlock would make one of them fail, and so
/// would a lock that nobody gives back.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn nothing_blocks_a_deletion_whatever_happens_at_once(pool: PgPool) {
    let m = Meeting::new(&pool).await;
    let (mut deleted, mut skipped) = (0, 0);
    for round in 0..25 {
        let someone = m.someone().await;
        m.add_old_records(&someone).await;
        let mut others = vec![
            Other::Login,
            Other::Refresh,
            Other::ReuseElsewhere,
            Other::EndElsewhere,
            Other::Verify,
            Other::AnotherCode,
            Other::Order,
            Other::CleanUp("clean_up_refresh_tokens"),
            Other::CleanUp("clean_up_sessions"),
            Other::CleanUp("clean_up_email_codes"),
            Other::CleanUp("clean_up_wrong_email_codes"),
            Other::Deletion,
        ];
        // Only these can prevent the deletion.
        let may_fail = round % 2 == 1;
        if may_fail {
            others.extend([Other::Reset, Other::Logout, Other::ReuseHere]);
        }
        // Each of them is sometimes earlier and sometimes later than the deletion.
        let count = others.len();
        others.rotate_left(round % count);
        others.insert(round % 5, Other::Deletion);
        let mut tasks = Vec::new();
        for other in others {
            let (m, someone) = (m.clone(), someone.clone());
            tasks.push((
                other,
                tokio::spawn(async move { m.act(other, &someone).await }),
            ));
        }
        let mut answers = Vec::new();
        for (other, task) in tasks {
            let answer = task.await.unwrap();
            let is_expected = match other {
                Other::Login => ["Ok(Started)", "Ok(PasswordChanged)"].contains(&&*answer),
                Other::Reset => ["Right", "Wrong"].contains(&&*answer),
                Other::Order => ["Ok(\"stored\")", "Ok(\"no account\")"].contains(&&*answer),
                Other::CleanUp(_) => ["Ok(\"0\")", "Ok(\"1\")"].contains(&&*answer),
                Other::Deletion => {
                    answers.push(answer.clone());
                    answer.starts_with("Ok(")
                }
                // The code has been replaced by the other one.
                Other::Verify => {
                    ["Ok(())", "Err(UnknownUser)", "Err(WrongCode)"].contains(&&*answer)
                }
                Other::AnotherCode => {
                    ["Ok(())", "Err(UnknownUser)", "Err(AlreadyVerified)"].contains(&&*answer)
                }
                _ => ["Ok(())", "Err(Unauthenticated)"].contains(&&*answer),
            };
            assert!(is_expected, "round {round}: {other:?} gave {answer}");
        }
        let successes = answers.iter().filter(|a| **a == "Ok(\"DELETED\")").count();
        if may_fail {
            assert!(successes <= 1, "{answers:?}");
        } else {
            assert_eq!(successes, 1, "{answers:?}");
        }
        deleted += successes;
        let what = format!("round {round}: {answers:?}");
        m.check_stored(&someone, successes == 1, &what).await;
        // What a clean-up skipped because it was locked is left, if the user is. The next run
        // removes it, so that no round finds the records of an earlier one.
        for function in [
            "clean_up_refresh_tokens",
            "clean_up_sessions",
            "clean_up_email_codes",
            "clean_up_wrong_email_codes",
        ] {
            let removed = m.clean_up(function).await;
            assert!(["0", "1"].map(ok).contains(&removed), "{what}: {removed:?}");
            skipped += usize::from(removed == ok("1"));
            assert_eq!(m.clean_up(function).await, ok("0"), "{what}: {function}");
        }
    }
    println!("{deleted} of 25 users were deleted, {skipped} old records were left for later");
    m.close().await;
}

/// As long as an order that hangs, and no longer.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_deletion_that_cannot_get_a_lock_gives_up_in_time(pool: PgPool) {
    store_two(&pool).await;
    let before = dump(&pool).await;
    let server = Access::new(&pool).as_server(&pool).await;
    for lock in [
        "SELECT 1 FROM accounts WHERE id = id(1) FOR UPDATE",
        "SELECT 1 FROM users WHERE id = id(1) FOR SHARE",
        "SELECT 1 FROM auth_sessions WHERE id = id(2) FOR UPDATE",
    ] {
        let mut holder = pool.begin().await.unwrap();
        let lock = sqlx::raw_sql(AssertSqlSafe(of('a', lock)));
        lock.execute(&mut *holder).await.unwrap();
        let start = Instant::now();
        let answer = delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
        assert_eq!(answer, Err("55P03".to_owned()));
        let waited = start.elapsed();
        assert!((2..6).contains(&waited.as_secs()), "{waited:?}");
        // Nothing is still locked, and nothing has changed.
        let free = of(
            'a',
            "SELECT 1 FROM accounts WHERE id = id(1) FOR KEY SHARE NOWAIT",
        );
        assert!(holder.rollback().await.is_ok());
        assert_eq!(run(&pool, &free).await, Ok(1));
        assert_eq!(dump(&pool).await, before);
    }
    let answer = delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
    assert_eq!(answer, ok("DELETED"));
    server.close().await;
}

/// The server allows ten seconds for a statement.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_user_with_very_many_records_is_deleted_in_time(pool: PgPool) {
    store_two(&pool).await;
    let many = "
        INSERT INTO auth_sessions
            SELECT gen_random_uuid(), id(1), now(), now() + interval '1 day', NULL, now(), NULL, NULL
            FROM generate_series(1, 10000);
        INSERT INTO refresh_tokens
            SELECT gen_random_uuid(), s.id, sha256((s.id::text || n)::bytea), now(),
                   CASE WHEN n > 1 THEN now() END
            FROM auth_sessions s, generate_series(1, 10) n
            WHERE s.user_id = id(1) AND s.id NOT IN (id(1), id(2));
        INSERT INTO audit_log
            SELECT gen_random_uuid(), id(1), 'SESSION_REVOKED', 'req_x', now(), s.id
            FROM auth_sessions s WHERE s.user_id = id(1)";
    run(&pool, &of('a', many)).await.unwrap();
    run(&pool, "ANALYZE").await.unwrap();
    let server = Access::new(&pool).as_server(&pool).await;
    let start = Instant::now();
    let answer = delete(&server, id('a', 1), id('a', 1), &hash_of('a')).await;
    let took = start.elapsed();
    assert_eq!(answer, ok("DELETED"));
    println!("a deletion of 10,000 sessions and 100,000 tokens took {took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    server.close().await;
    let left = "SELECT count(*)::text FROM auth_sessions UNION ALL
                SELECT count(*)::text FROM refresh_tokens";
    assert_eq!(column(&pool, left).await, ["2", "3"]);
}

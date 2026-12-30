//! Refreshing, listing and ending sessions with the real database. What is stored is always
//! read from the tables by their owner.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use application::ports::{
    CommitError, IdGenerator as _, NewSession, RepositoryError, Rotation, SecretGenerator as _,
    SessionStart, SessionStore as _, SessionStoreError,
};
use application::test_support::contracts::StoredSession;
use application::test_support::fakes::{FakeAccessTokens, FixedClock};
use application::test_support::samples::{PREPARED_HASH, at};
use application::{Caller, SessionError, SessionPorts, SessionService, SessionTokens};
use domain::policy::SESSION_LIFETIME;
use domain::{
    PasswordHash, RefreshToken, RefreshTokenId, SessionEndReason, SessionId, SessionPosition,
    UserId,
};
use infrastructure::{AccountLimits, Database, SystemSecrets, UuidV7Generator};
use sqlx::PgPool;
use tokio::task::JoinSet;
use uuid::Uuid;

use super::contracts::{LIMITS, stored_session};
use super::failures::Log;
use super::relay::{Line, Relay};
use super::{Access, column, run};

/// A server with a clock that moves only when a test moves it.
struct Setup {
    pool: PgPool,
    database: Database,
    clock: Arc<FixedClock>,
    limits: AccountLimits,
    sessions: SessionService,
}

/// A device that is signed in.
struct Device {
    caller: Caller,
    token: RefreshToken,
}

impl Setup {
    async fn new(pool: &PgPool, limits: AccountLimits) -> Self {
        let database = Access::new(pool).connect().await;
        Self::with(pool, database, limits)
    }

    fn with(pool: &PgPool, database: Database, limits: AccountLimits) -> Self {
        let clock = Arc::new(FixedClock::new(at(0)));
        let sessions = SessionService::new(SessionPorts {
            store: Arc::new(database.sessions(limits)),
            reader: Arc::new(database.sessions(limits)),
            tokens: Arc::new(FakeAccessTokens::new(clock.clone())),
            secrets: Arc::new(SystemSecrets),
            ids: Arc::new(UuidV7Generator),
            clock: clock.clone(),
        });
        Self {
            pool: pool.clone(),
            database,
            clock,
            limits,
            sessions,
        }
    }

    async fn user(&self) -> UserId {
        let id = new_id();
        let insert = "INSERT INTO users (id, email, password_hash, adult_declared_at,
                                         notice_version, notice_accepted_at, created_at)
                      VALUES ($1, $1 || '@example.com', '$argon2id$none', now(), 'x', now(), now())";
        let insert = sqlx::query(insert).bind(id);
        insert.execute(&self.pool).await.unwrap();
        UserId::from_uuid(id)
    }

    /// A login at this second.
    async fn sign_in(&self, user_id: UserId, second: i64) -> Device {
        let (session, token) = new_session(second);
        let store = self.database.sessions(self.limits);
        let started = store.start(user_id, &prepared(), &session).await;
        assert_eq!(started, Ok(SessionStart::Started));
        Device {
            caller: Caller {
                user_id,
                session_id: session.id,
            },
            token,
        }
    }

    async fn refresh(&self, token: &RefreshToken) -> Result<SessionTokens, SessionError> {
        self.sessions.refresh(token.reveal(), "req_test").await
    }

    async fn end(&self, caller: &Device, target: &Device) -> Result<(), SessionError> {
        let target = target.caller.session_id;
        self.sessions.end(caller.caller, target, "req_test").await
    }

    async fn stored(&self, device: &Device) -> StoredSession {
        let id = device.caller.session_id;
        stored_session(&self.pool, id).await.unwrap()
    }

    /// The pages of the list from here on, with `between` run after each page.
    async fn read_on(
        &self,
        caller: &Device,
        mut after: Option<SessionPosition>,
        limit: u16,
        mut between: impl AsyncFnMut(usize),
    ) -> Vec<SessionId> {
        let mut ids = Vec::new();
        for number in 0.. {
            let page = self.sessions.list(caller.caller, after, limit).await;
            let page = page.unwrap();
            for session in &page.sessions {
                let is_own = session.id == caller.caller.session_id;
                assert_eq!(session.is_current, is_own);
                ids.push(session.id);
            }
            after = page.next;
            if after.is_none() {
                break;
            }
            assert_eq!(page.sessions.len(), usize::from(limit));
            between(number).await;
        }
        ids
    }

    async fn read_all(&self, caller: &Device, limit: u16) -> Vec<SessionId> {
        self.read_on(caller, None, limit, async |_| {}).await
    }
}

/// The hash of the users of these tests.
fn prepared() -> PasswordHash {
    PasswordHash::from_stored(PREPARED_HASH.to_owned())
}

fn new_id() -> Uuid {
    UuidV7Generator.new_id()
}

pub fn new_session(second: i64) -> (NewSession, RefreshToken) {
    let token = SystemSecrets.refresh_token().unwrap();
    let session = NewSession {
        id: SessionId::from_uuid(new_id()),
        device_label: None,
        created_at: at(second),
        expires_at: at(second) + SESSION_LIFETIME,
        refresh_token_id: RefreshTokenId::from_uuid(new_id()),
        refresh_token_hash: SystemSecrets.refresh_token_hash(&token),
    };
    (session, token)
}

fn live_tokens(session: &StoredSession) -> usize {
    let tokens = session.tokens.iter();
    tokens.filter(|token| token.used_at.is_none()).count()
}

/// More requests than connections.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_twenty_refreshes_at_once_one_succeeds(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    let user = s.user().await;
    let (device, other) = (s.sign_in(user, 0).await, s.sign_in(user, 0).await);
    let mut tasks = JoinSet::new();
    for _ in 0..20 {
        let (sessions, token) = (s.sessions.clone(), device.token.clone());
        tasks.spawn(async move { sessions.refresh(token.reveal(), "req_test").await });
    }
    let results = tasks.join_all().await;
    let mut winners = results.iter().filter_map(|result| result.as_ref().ok());
    let winner = winners.next().unwrap();
    assert!(winners.next().is_none());
    for error in results.iter().filter_map(|result| result.as_ref().err()) {
        assert_eq!(*error, SessionError::Unauthenticated);
    }
    let stored = s.stored(&device).await;
    assert_eq!(stored.end, Some((SessionEndReason::TokenReuse, at(0))));
    assert_eq!((stored.tokens.len(), stored.records.len()), (2, 1));
    // The session ended for the winner, too, and for no other device.
    let error = s.refresh(&winner.refresh_token).await.unwrap_err();
    assert_eq!(error, SessionError::Unauthenticated);
    s.refresh(&other.token).await.unwrap();
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn after_a_logout_no_refresh_keeps_the_session(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    for round in 0..20 {
        let (device, other) = (s.sign_in(user, 0).await, s.sign_in(user, 0).await);
        let is_own = round % 2 == 0;
        let end = async {
            if is_own {
                s.sessions.logout(device.caller, "req_test").await
            } else {
                s.end(&other, &device).await
            }
        };
        let (ended, refreshed) = tokio::join!(end, s.refresh(&device.token));
        assert_eq!(ended, Ok(()));
        let stored = s.stored(&device).await;
        let reason = if is_own {
            SessionEndReason::Logout
        } else {
            SessionEndReason::UserRevoked
        };
        assert_eq!(stored.end, Some((reason, at(0))));
        let newest = match refreshed {
            Ok(tokens) => tokens.refresh_token,
            Err(error) => {
                assert_eq!(error, SessionError::Unauthenticated);
                device.token.clone()
            }
        };
        let late = s.refresh(&newest).await.unwrap_err();
        assert_eq!(late, SessionError::Unauthenticated);
        assert!(s.stored(&other).await.end.is_none());
    }
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn any_of_a_hundred_old_tokens_is_recognised(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let mut devices = Vec::new();
    for _ in 0..3 {
        devices.push(s.sign_in(user, 0).await);
    }
    for (device, reused) in devices.iter().zip([0, 50, 99]) {
        let mut tokens = vec![device.token.clone()];
        for second in 1..=100 {
            s.clock.set(at(second));
            let next = s.refresh(tokens.last().unwrap()).await.unwrap();
            tokens.push(next.refresh_token);
        }
        let stored = s.stored(device).await;
        assert_eq!((stored.tokens.len(), live_tokens(&stored)), (101, 1));
        assert_eq!(stored.expires_at, at(100) + SESSION_LIFETIME);
        let error = s.refresh(&tokens[reused]).await.unwrap_err();
        assert_eq!(error, SessionError::Unauthenticated);
        let end = s.stored(device).await.end.map(|(reason, _)| reason);
        assert_eq!(end, Some(SessionEndReason::TokenReuse));
        s.clock.set(at(0));
    }
    s.database.close().await;
}

/// The commit is lost on its way, or its answer is. The server cannot tell which, says so,
/// and does nothing more; the state is the old or the new one.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn after_an_unknown_refresh_the_old_or_the_new_state_is_stored(pool: PgPool) {
    let access = Access::new(&pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    let s = Setup::with(&pool, database, LIMITS);
    let user = s.user().await;
    for (line, is_stored) in [(Line::LosesCommit, false), (Line::LosesAnswer, true)] {
        let device = s.sign_in(user, 0).await;
        let before = s.stored(&device).await;
        s.clock.set(at(10));
        relay.set(line);
        let error = s.refresh(&device.token).await.unwrap_err();
        assert_eq!(error, SessionError::OutcomeUnknown, "{line:?}");
        assert_eq!(relay.line(), Line::Closed, "{line:?}");
        relay.set(Line::Works);
        // Longer than a repetition or another write would take.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let after = s.stored(&device).await;
        assert_eq!((after.end, live_tokens(&after)), (None, 1), "{line:?}");
        if is_stored {
            assert_eq!(after.tokens[0].used_at, Some(at(10)));
            assert_eq!(after.tokens.len(), 2);
            assert_eq!(after.expires_at, at(10) + SESSION_LIFETIME);
        } else {
            assert_eq!(after, before);
        }
        // What a client must not do, because it cannot know which of the two follows.
        let again = s.refresh(&device.token).await;
        let end = s.stored(&device).await.end;
        assert_eq!((again.is_err(), end.is_some()), (is_stored, is_stored));
        s.clock.set(at(0));
    }
    s.database.close().await;
}

/// The same for a login, a logout, and the end of a session after reuse.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn every_other_unknown_outcome_is_reported_as_well(pool: PgPool) {
    let access = Access::new(&pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    let s = Setup::with(&pool, database, LIMITS);
    let user = s.user().await;
    for (line, is_stored) in [(Line::LosesCommit, false), (Line::LosesAnswer, true)] {
        let (session, _) = new_session(0);
        relay.set(line);
        let store = s.database.sessions(LIMITS);
        let started = store.start(user, &prepared(), &session).await;
        assert_eq!(started, Err(SessionStoreError::OutcomeUnknown), "{line:?}");
        relay.set(Line::Works);
        let found = stored_session(&pool, session.id).await;
        assert_eq!(found.is_some(), is_stored, "{line:?}");

        let device = s.sign_in(user, 0).await;
        relay.set(line);
        let ended = s.sessions.logout(device.caller, "req_test").await;
        assert_eq!(ended, Err(SessionError::OutcomeUnknown), "{line:?}");
        relay.set(Line::Works);
        let end = s.stored(&device).await.end;
        assert_eq!(end.is_some(), is_stored, "{line:?}");
        // This may be repeated: the result is the same.
        let ended = s.sessions.logout(device.caller, "req_test").await;
        assert_eq!(ended, Ok(()));

        let device = s.sign_in(user, 0).await;
        s.refresh(&device.token).await.unwrap();
        relay.set(line);
        let error = s.refresh(&device.token).await.unwrap_err();
        assert_eq!(error, SessionError::OutcomeUnknown, "{line:?}");
        relay.set(Line::Works);
        let stored = s.stored(&device).await;
        assert_eq!(stored.end.is_some(), is_stored, "{line:?}");
        assert_eq!(stored.records.len(), usize::from(is_stored), "{line:?}");
        let error = s.refresh(&device.token).await.unwrap_err();
        assert_eq!(error, SessionError::Unauthenticated);
        assert_eq!(s.stored(&device).await.records.len(), 1);
    }
    s.database.close().await;
}

/// The network fails without closing the connection, so nothing ever answers.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_silent_line_during_the_commit_is_an_unknown_outcome(pool: PgPool) {
    let access = Access::new(&pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    let limits = AccountLimits {
        answer: Duration::from_secs(2),
        ..LIMITS
    };
    let s = Setup::with(&pool, database, limits);
    let user = s.user().await;
    let device = s.sign_in(user, 0).await;
    let hash = SystemSecrets.refresh_token_hash(&device.token);
    let store = s.database.sessions(limits);
    let mut tx = store.lock_by_token(&hash).await.unwrap().unwrap();
    let (next, _) = new_session(10);
    let rotation = Rotation {
        token_id: next.refresh_token_id,
        token_hash: next.refresh_token_hash,
        issued_at: at(10),
        last_used_at: at(10),
        expires_at: next.expires_at,
    };
    tx.rotate(&rotation).await.unwrap();
    relay.set(Line::Silent);
    let start = Instant::now();
    assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
    let waited = start.elapsed();
    let expected = Duration::from_millis(1_900)..Duration::from_secs(5);
    assert!(expected.contains(&waited), "{waited:?}");
    relay.set(Line::Closed);
    let error = store.lock_by_token(&hash).await.err();
    assert_eq!(error, Some(RepositoryError::Unavailable));
    relay.set(Line::Works);
    s.database.close().await;
}

/// One statement after the other is refused. What the statements before it changed is undone,
/// and the log names the step but nothing secret.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failure_at_any_statement_leaves_the_state_before(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let (fresh, used) = (s.sign_in(user, 0).await, s.sign_in(user, 0).await);
    s.clock.set(at(10));
    s.refresh(&used.token).await.unwrap();
    let before = [s.stored(&fresh).await, s.stored(&used).await];
    let first = before[0].tokens[0].id;
    let only_first = format!("id = '{first}'");
    let (refresh, reuse, end) = (0, 1, 2);
    for (action, table, rule) in [
        (refresh, "refresh_tokens", "used_at IS NULL"),
        (refresh, "refresh_tokens", &only_first),
        (refresh, "auth_sessions", "last_used_at = created_at"),
        (reuse, "auth_sessions", "revoked_at IS NULL"),
        (reuse, "audit_log", "session_id IS NULL"),
        (end, "auth_sessions", "revoked_at IS NULL"),
        (end, "audit_log", "session_id IS NULL"),
    ] {
        let refuse = format!("ALTER TABLE {table} ADD CONSTRAINT planned CHECK ({rule}) NOT VALID");
        run(&pool, &refuse).await.unwrap();
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        let error = match action {
            0 => s.refresh(&fresh.token).await.unwrap_err(),
            1 => s.refresh(&used.token).await.unwrap_err(),
            _ => s.end(&used, &fresh).await.unwrap_err(),
        };
        drop(guard);
        assert_eq!(error, SessionError::Unavailable, "{table}: {rule}");
        let after = [s.stored(&fresh).await, s.stored(&used).await];
        assert_eq!(after, before, "{table}: {rule}");
        let text = log.text();
        assert!(text.contains("planned"), "{table}: {rule}");
        for secret in [&first.to_string(), "Failing row", "req_test"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        let allow = format!("ALTER TABLE {table} DROP CONSTRAINT planned");
        run(&pool, &allow).await.unwrap();
    }
    s.refresh(&fresh.token).await.unwrap();
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn pages_of_any_size_show_every_live_session_once(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    // Many with the same time. Others ended, expired or belong to somebody else.
    let many = "INSERT INTO auth_sessions
                    (id, user_id, created_at, last_used_at, expires_at, revoked_at, revoke_reason)
                SELECT gen_random_uuid(), $1, $2 - (n / 7) * interval '1 s',
                       $2 - (n / 7) * interval '1 s',
                       $2 + CASE WHEN n % 3 = 1 THEN interval '1 s' ELSE interval '30 days' END,
                       CASE WHEN n % 3 = 2 THEN $2 END, CASE WHEN n % 3 = 2 THEN 'LOGOUT' END
                FROM generate_series(1, 3 * $3) n";
    for (others, limits) in [
        (0, &[1, 50][..]),
        (1, &[1, 2, 3]),
        (49, &[49, 50, 51]),
        (50, &[50]),
        (204, &[7, 50, 200, 204, 205]),
    ] {
        let user = s.user().await;
        let device = s.sign_in(user, 0).await;
        let insert = sqlx::query(many)
            .bind(user.as_uuid())
            .bind(at(0) + Duration::from_secs(1))
            .bind(others);
        insert.execute(&pool).await.unwrap();
        s.clock.set(at(10));
        // Sorted by PostgreSQL in another way than by the adapter.
        let expected = "SELECT id::text FROM auth_sessions
                        WHERE user_id = (SELECT id FROM users ORDER BY id DESC LIMIT 1)
                              AND revoked_at IS NULL
                              AND expires_at > last_used_at + interval '1 day'
                        ORDER BY extract(epoch FROM created_at) DESC, id::text COLLATE \"C\" DESC";
        let expected = column(&pool, expected).await;
        assert_eq!(expected.len(), usize::try_from(others).unwrap() + 1);
        for limit in limits {
            let ids = s.read_all(&device, *limit).await;
            let ids: Vec<_> = ids.iter().map(ToString::to_string).collect();
            assert_eq!(ids, expected, "{others} others, {limit} at a time");
        }
    }
    s.database.close().await;
}

/// Between two pages, sessions are refreshed, started and ended, also the one that the cursor
/// was made from. What was there at the start and stays live is shown exactly once.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn changes_between_the_pages_move_no_other_session(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let mut devices = Vec::new();
    for i in 0..12 {
        devices.push(s.sign_in(user, i / 2).await);
    }
    // In the order of the list. The caller is in the middle of it.
    devices.sort_by_key(|device| device.caller.session_id);
    devices.reverse();
    let caller = &devices[5];
    s.clock.set(at(20));
    let id = |device: &Device| device.caller.session_id;
    let seen = s
        .read_on(caller, None, 3, async |page| match page {
            0 => {
                // The last one of the first page, from which the cursor was made; one that is
                // still to come; one from each part that is refreshed; and a new one.
                s.end(caller, &devices[2]).await.unwrap();
                s.end(caller, &devices[7]).await.unwrap();
                s.refresh(&devices[0].token).await.unwrap();
                s.refresh(&devices[10].token).await.unwrap();
                s.sign_in(user, 20).await;
            }
            1 => {
                s.refresh(&caller.token).await.unwrap();
            }
            _ => {}
        })
        .await;
    let expected = devices.iter().enumerate().filter(|(i, _)| *i != 7);
    let expected: Vec<_> = expected.map(|(_, device)| id(device)).collect();
    assert_eq!(seen, expected);
    s.database.close().await;
}

/// The cursor holds a position and no rights: with that of somebody else, everybody still
/// sees only their own sessions.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_foreign_position_shows_only_own_sessions(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let (asha, ravi) = (s.user().await, s.user().await);
    let (old, new) = (s.sign_in(asha, 1).await, s.sign_in(asha, 5).await);
    let foreign = [s.sign_in(ravi, 0).await, s.sign_in(ravi, 3).await];
    s.clock.set(at(10));
    let position = SessionPosition {
        created_at: at(3),
        id: foreign[1].caller.session_id,
    };
    let seen = s.read_on(&new, Some(position), 50, async |_| {}).await;
    assert_eq!(seen, [old.caller.session_id]);
    // Nor does a session of one user open the list of another.
    let mixed = Caller {
        user_id: ravi,
        ..new.caller
    };
    let listed = s.sessions.list(mixed, None, 50).await;
    assert_eq!(listed, Err(SessionError::Unauthenticated));
    s.database.close().await;
}

/// The accepted limit of the list (M5-9): a session that starts after the clock was set back
/// can be missing until the list is read again from its start.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn after_the_clock_went_back_the_next_reading_is_complete(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let mut devices = Vec::new();
    for i in 0..4 {
        devices.push(s.sign_in(user, 100 + i).await);
    }
    s.clock.set(at(110));
    let mut late = Vec::new();
    let seen = s
        .read_on(&devices[0], None, 2, async |_| {
            // Between the two that the first page showed.
            let (mut session, _) = new_session(102);
            session.created_at += Duration::from_millis(500);
            let store = s.database.sessions(LIMITS);
            let started = store.start(user, &prepared(), &session).await;
            assert_eq!(started, Ok(SessionStart::Started));
            late.push(session.id);
        })
        .await;
    let before: Vec<_> = devices.iter().rev().map(|d| d.caller.session_id).collect();
    assert_eq!(seen, before, "the others are shown once, as ever");
    let again: HashSet<_> = s.read_all(&devices[0], 2).await.into_iter().collect();
    assert_eq!(again.len(), 5);
    assert!(again.contains(&late[0]));
    s.database.close().await;
}

/// Two devices that end each other lock both sessions in the same order. The wrong order is a
/// deadlock only if both meet between two locks, so it is looked at directly: while somebody
/// else has the first session, the second is still free.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn two_sessions_are_locked_in_the_order_of_their_ids(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    let user = s.user().await;
    // `pg_stat_activity` alone does not tell the owner of the tables what the server waits for.
    let waiting = "SELECT pid::text FROM pg_locks JOIN pg_stat_activity USING (pid)
                   WHERE datname = current_database() AND NOT granted";
    for is_caller_first in [true, false] {
        let mut devices = [s.sign_in(user, 0).await, s.sign_in(user, 0).await];
        devices.sort_by_key(|device| device.caller.session_id);
        let [first, second] = &devices;
        let mut holder = pool.begin().await.unwrap();
        let lock = "SELECT 1 FROM auth_sessions WHERE id = $1 FOR UPDATE NOWAIT";
        let hold = sqlx::query(lock).bind(first.caller.session_id.as_uuid());
        hold.execute(&mut *holder).await.unwrap();
        let end = async {
            if is_caller_first {
                s.end(first, second).await
            } else {
                s.end(second, first).await
            }
        };
        let look = async {
            let start = Instant::now();
            while column(&pool, waiting).await.is_empty() {
                assert!(start.elapsed() < Duration::from_secs(2), "it does not wait");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let free = sqlx::query(lock).bind(second.caller.session_id.as_uuid());
            let free = free.execute(&pool).await;
            holder.rollback().await.unwrap();
            free
        };
        let (ended, free) = tokio::join!(end, look);
        assert!(free.is_ok(), "caller first: {is_caller_first}");
        assert_eq!(ended, Ok(()));
    }
    s.database.close().await;
}

/// A device that signed in before this milestone stays signed in after the migration.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn a_token_of_the_registration_works_after_the_migration(pool: PgPool) {
    let mut before = sqlx::migrate!("../../migrations");
    before.migrations.to_mut().truncate(4);
    before.run(&pool).await.unwrap();
    let (session, token) = new_session(0);
    let user = new_id();
    let insert = "INSERT INTO users VALUES
                      ($1, 'asha@example.com', NULL, '$argon2id$x', NULL, now(), 'x', now(), now())";
    sqlx::query(insert).bind(user).execute(&pool).await.unwrap();
    let insert = "INSERT INTO auth_sessions (id, user_id, created_at, expires_at)
                  VALUES ($1, $2, $3, $4)";
    let insert = sqlx::query(insert)
        .bind(session.id.as_uuid())
        .bind(user)
        .bind(session.created_at)
        .bind(session.expires_at);
    insert.execute(&pool).await.unwrap();
    let insert = "INSERT INTO refresh_tokens (id, session_id, token_hash, issued_at)
                  VALUES ($1, $2, sha256(convert_to($3, 'UTF8')), $4)";
    let insert = sqlx::query(insert)
        .bind(session.refresh_token_id.as_uuid())
        .bind(session.id.as_uuid())
        .bind(token.reveal())
        .bind(session.created_at);
    insert.execute(&pool).await.unwrap();
    sqlx::migrate!("../../migrations").run(&pool).await.unwrap();

    let s = Setup::new(&pool, LIMITS).await;
    s.clock.set(at(60));
    let next = s.refresh(&token).await.unwrap();
    s.refresh(&next.refresh_token).await.unwrap();
    let error = s.refresh(&token).await.unwrap_err();
    assert_eq!(error, SessionError::Unauthenticated);
    let stored = stored_session(&pool, session.id).await.unwrap();
    assert!(stored.end.is_some());
    s.database.close().await;
}

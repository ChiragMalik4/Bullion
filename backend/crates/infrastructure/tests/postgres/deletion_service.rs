//! The deletion as the server runs it: the service, the login that it shares its counters with,
//! real password hashes and the real database. What the function deletes is tested in
//! `deletion`, and how the adapter fails in `user_deletion`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use application::ports::{
    AccessTokens as _, Clock as _, Deletion, DeletionOrder, PasswordCheck, PasswordHasher,
    PasswordHasherError, UserDeletion, UserDeletionError,
};
use application::test_support::fakes::{FakeAccessTokens, ManualClock};
use application::{
    Caller, ClientNetwork, DeletionError, DeletionPorts, LoginError, LoginPorts, LoginRequest,
    LoginService, RateLimiter, UserDeletionService,
};
use async_trait::async_trait;
use domain::CodePurpose::ResetPassword;
use domain::{Password, PasswordHash};
use infrastructure::{
    Argon2PasswordHasher, Database, PostgresDeletion, SystemClock, SystemSecrets, TokioBackground,
    TokioPause, UuidV7Generator,
};
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use super::Access;
use super::codes::{self, Outcome, User};
use super::contracts::LIMITS;
use super::deletion::{Dump, dump};
use super::registration::{register, service_with};
use super::relay::{Line, Relay};

const PASSWORD: &str = "a long enough secret";
const WRONG: &str = "not the right secret";

type Answer = Result<(), DeletionError>;

/// The real hasher. A comparison can be stopped when it has ended, before anybody knows.
struct Stoppable {
    hasher: Argon2PasswordHasher,
    stops: AtomicBool,
    compared: Semaphore,
    released: Semaphore,
}

impl Stoppable {
    fn stop_next(&self) {
        self.stops.store(true, Ordering::SeqCst);
    }

    async fn until_compared(&self) {
        self.compared.acquire().await.unwrap().forget();
    }

    fn release(&self) {
        self.released.add_permits(1);
    }
}

#[async_trait]
impl PasswordHasher for Stoppable {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        self.hasher.hash(password).await
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        let stops = self.stops.swap(false, Ordering::SeqCst);
        let checked = self.hasher.verify(password, stored).await;
        if stops {
            self.compared.add_permits(1);
            self.released.acquire().await.unwrap().forget();
        }
        checked
    }
}

/// Counts what the service asks for.
struct Counted {
    deletion: PostgresDeletion,
    calls: AtomicUsize,
}

#[async_trait]
impl UserDeletion for Counted {
    async fn delete(&self, order: &DeletionOrder<'_>) -> Result<Deletion, UserDeletionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.deletion.delete(order).await
    }
}

struct Setup {
    pool: PgPool,
    database: Database,
    hasher: Arc<Stoppable>,
    tokens: Arc<FakeAccessTokens>,
    counted: Arc<Counted>,
    logins: LoginService,
    deletions: UserDeletionService,
}

impl Setup {
    async fn new(pool: &PgPool) -> Self {
        let database = Access::new(pool).connect().await;
        Self::with(pool, database).await
    }

    /// Behind a line that can fail.
    async fn remote(pool: &PgPool) -> (Self, Relay) {
        let access = Access::new(pool);
        let relay = Relay::to(&access.port.to_string());
        let database = access.connect_at(relay.port.parse().unwrap()).await;
        (Self::with(pool, database).await, relay)
    }

    async fn with(pool: &PgPool, database: Database) -> Self {
        let hasher = Arc::new(Stoppable {
            hasher: Argon2PasswordHasher::start().await.unwrap(),
            stops: AtomicBool::new(false),
            compared: Semaphore::new(0),
            released: Semaphore::new(0),
        });
        let tokens = Arc::new(FakeAccessTokens::new(Arc::new(SystemClock)));
        let counted = Arc::new(Counted {
            deletion: database.user_deletion(LIMITS),
            calls: AtomicUsize::new(0),
        });
        let logins = LoginService::new(
            Arc::new(RateLimiter::new(Arc::new(ManualClock::default()))),
            LoginPorts {
                credentials: Arc::new(database.credentials()),
                sessions: Arc::new(database.sessions(LIMITS)),
                passwords: hasher.clone(),
                tokens: tokens.clone(),
                secrets: Arc::new(SystemSecrets),
                ids: Arc::new(UuidV7Generator),
                clock: Arc::new(SystemClock),
                pause: Arc::new(TokioPause),
            },
        );
        let ports = DeletionPorts {
            credentials: Arc::new(database.own_credentials()),
            deletion: counted.clone(),
            ids: Arc::new(UuidV7Generator),
            clock: Arc::new(SystemClock),
        };
        Self {
            pool: pool.clone(),
            deletions: UserDeletionService::new(&logins, ports),
            database,
            hasher,
            tokens,
            counted,
            logins,
        }
    }

    /// Registered and signed in a second time. The registration of these tests stores no real
    /// hash, so the owner of the tables replaces it.
    async fn user(&self) -> Caller {
        let background = Arc::new(TokioBackground::default());
        let service = service_with(&self.database, LIMITS, Arc::default(), background);
        let id = register(&service, "new@example.com").await.unwrap().user.id;
        let password = Password::enter(PASSWORD).unwrap();
        let hash = self.hasher.hash(password).await.unwrap();
        let update = "UPDATE users SET password_hash = $2, email = id || '@Example.com'
                      WHERE id = $1";
        let update = sqlx::query(update).bind(id.as_uuid()).bind(hash.reveal());
        update.execute(&self.pool).await.unwrap();
        self.sign_in(User(id)).await.unwrap()
    }

    async fn sign_in(&self, user: User) -> Result<Caller, LoginError> {
        sign_in(self.logins.clone(), self.tokens.clone(), user).await
    }

    async fn delete(&self, caller: Caller, password: &str) -> Answer {
        self.deletions.delete(caller, Some(password), from(1)).await
    }

    fn spawn(&self, caller: Caller) -> JoinHandle<Answer> {
        let deletions = self.deletions.clone();
        tokio::spawn(async move { deletions.delete(caller, Some(PASSWORD), from(1)).await })
    }

    /// A deletion whose password has just been compared, and is right.
    async fn compared(&self, caller: Caller) -> JoinHandle<Answer> {
        self.hasher.stop_next();
        let deletion = self.spawn(caller);
        self.hasher.until_compared().await;
        deletion
    }

    /// How often the database was asked for a deletion since the last call.
    fn calls(&self) -> usize {
        self.counted.calls.swap(0, Ordering::SeqCst)
    }
}

async fn sign_in(
    logins: LoginService,
    tokens: Arc<FakeAccessTokens>,
    user: User,
) -> Result<Caller, LoginError> {
    let request = LoginRequest {
        email: Some(format!("{}@example.com", user.0)),
        password: Some(PASSWORD.to_owned()),
        device_label: None,
    };
    let tokens_of_login = logins.login(request, from(1)).await?.tokens;
    let claims = tokens.verify(tokens_of_login.access_token.reveal());
    let claims = claims.unwrap();
    Ok(Caller {
        user_id: claims.user_id,
        session_id: claims.session_id,
    })
}

fn from(client: u8) -> ClientNetwork {
    ClientNetwork::of([192, 0, 2, client].into())
}

/// Fails unless everything is as before this user came, except for entries about nobody. One of
/// them is about the deletion.
fn assert_gone(before: &Dump, mut after: Dump) {
    let entries = after.get_mut("audit_log").unwrap();
    let anonymous: Vec<_> = entries
        .extract_if(.., |entry| entry["actor_user_id"].is_null())
        .collect();
    assert_eq!(&after, before);
    for entry in &anonymous {
        assert_eq!(entry["session_id"], Value::Null);
        assert_eq!(entry["request_id"], Value::Null);
    }
    let deletions = anonymous.iter();
    let deletions = deletions.filter(|entry| entry["action"] == "ACCOUNT_DELETED");
    assert_eq!(deletions.count(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn only_the_right_password_deletes_the_user_and_nobody_else(pool: PgPool) {
    let s = Setup::new(&pool).await;
    let other = s.user().await;
    let before = dump(&pool).await;
    let user = s.user().await;
    let stored = dump(&pool).await;
    assert_ne!(stored, before);

    let answer = s.delete(user, WRONG).await;
    assert_eq!(answer, Err(DeletionError::WrongPassword));
    // The own user with the session of somebody else.
    let mixed = Caller {
        session_id: other.session_id,
        ..user
    };
    assert_eq!(s.calls(), 0);
    let answer = s.delete(mixed, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Unauthenticated));
    assert_eq!(s.calls(), 1);
    assert_eq!(dump(&pool).await, stored);

    assert_eq!(s.delete(user, PASSWORD).await, Ok(()));
    assert_eq!(s.calls(), 1);
    assert_gone(&before, dump(&pool).await);
    let answer = s.delete(user, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Unauthenticated));
    assert_eq!(s.calls(), 0);
    let answer = s.sign_in(User(user.user_id)).await;
    assert_eq!(answer.err(), Some(LoginError::WrongCredentials));
    s.database.close().await;
}

/// A real reset and a real logout, each between the comparison and the deletion.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_reset_or_a_logout_after_the_comparison_prevents_the_deletion(pool: PgPool) {
    let s = Setup::new(&pool).await;
    let other = codes::Setup::new(&pool, LIMITS).await;
    // The registration has just sent an email, and the next one has to wait for a minute.
    let later = SystemClock.now() + Duration::from_secs(120);
    other.clock.set(later);

    let user = s.user().await;
    let own = User(user.user_id);
    let code = other.code(own, ResetPassword).await;
    let deletion = s.compared(user).await;
    let reset = other.enter(own, ResetPassword, &code).await;
    assert_eq!(reset, Outcome::Right);
    let stored = dump(&pool).await;
    s.hasher.release();
    // The reset has also ended the session, but the password is checked first.
    let answer = deletion.await.unwrap();
    assert_eq!(answer, Err(DeletionError::WrongPassword));
    assert_eq!((s.calls(), dump(&pool).await), (1, stored));

    let user = s.user().await;
    let deletion = s.compared(user).await;
    other.sessions.logout(user, "req_test").await.unwrap();
    let stored = dump(&pool).await;
    s.hasher.release();
    let answer = deletion.await.unwrap();
    assert_eq!(answer, Err(DeletionError::Unauthenticated));
    assert_eq!((s.calls(), dump(&pool).await), (1, stored));
    other.database.close().await;
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_login_at_the_same_time_leaves_no_session(pool: PgPool) {
    let s = Setup::new(&pool).await;
    let before = dump(&pool).await;
    // The login has compared, then the user is deleted.
    let user = s.user().await;
    s.hasher.stop_next();
    let (logins, tokens) = (s.logins.clone(), s.tokens.clone());
    let login = tokio::spawn(sign_in(logins, tokens, User(user.user_id)));
    s.hasher.until_compared().await;
    assert_eq!(s.delete(user, PASSWORD).await, Ok(()));
    s.hasher.release();
    let answer = login.await.unwrap();
    assert_eq!(answer.err(), Some(LoginError::WrongCredentials));
    assert_gone(&before, dump(&pool).await);

    // The deletion has compared, then a session starts.
    let before = dump(&pool).await;
    let user = s.user().await;
    let deletion = s.compared(user).await;
    s.sign_in(User(user.user_id)).await.unwrap();
    s.hasher.release();
    assert_eq!(deletion.await.unwrap(), Ok(()));
    let mut after = dump(&pool).await;
    // The entries of the first deletion were there before.
    let entries = after.get_mut("audit_log").unwrap();
    entries.retain(|entry| !before["audit_log"].contains(entry));
    let mut others = before.clone();
    others.get_mut("audit_log").unwrap().clear();
    assert_gone(&others, after);
    s.database.close().await;
}

/// Both have compared the right password before either deletes.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_two_deletions_at_once_one_succeeds(pool: PgPool) {
    let s = Setup::new(&pool).await;
    let before = dump(&pool).await;
    let user = s.user().await;
    let first = s.compared(user).await;
    let second = s.compared(user).await;
    s.hasher.release();
    s.hasher.release();
    let mut answers = [first.await.unwrap(), second.await.unwrap()];
    answers.sort_by_key(Result::is_err);
    assert_eq!(answers, [Ok(()), Err(DeletionError::Unauthenticated)]);
    assert_eq!(s.calls(), 2);
    assert_gone(&before, dump(&pool).await);
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn after_a_lost_commit_the_service_does_not_try_again(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    let before = dump(&pool).await;
    let user = s.user().await;
    let stored = dump(&pool).await;
    for (line, is_deleted) in [(Line::LosesCommit, false), (Line::LosesAnswer, true)] {
        let deletion = s.compared(user).await;
        relay.set(line);
        s.hasher.release();
        let answer = deletion.await.unwrap();
        assert_eq!(answer, Err(DeletionError::OutcomeUnknown), "{line:?}");
        // From here on, a second attempt would succeed.
        relay.set(Line::Works);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(s.calls(), 1, "{line:?}");
        if is_deleted {
            assert_gone(&before, dump(&pool).await);
        } else {
            assert_eq!(dump(&pool).await, stored);
        }
    }
    let answer = s.delete(user, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Unauthenticated));
    s.database.close().await;
}

/// More often than the login may fail, so none of it counts.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_database_that_is_away_or_busy_is_no_failed_attempt(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    let user = s.user().await;
    let stored = dump(&pool).await;
    relay.set(Line::Closed);
    for _ in 0..3 {
        let answer = s.delete(user, PASSWORD).await;
        assert_eq!(answer, Err(DeletionError::Unavailable));
    }
    assert_eq!(s.calls(), 0);
    relay.set(Line::Works);

    // Like an order.
    let mut order = pool.begin().await.unwrap();
    let lock = "SELECT id FROM accounts WHERE user_id = $1 FOR UPDATE";
    let lock = sqlx::query(lock).bind(user.user_id.as_uuid());
    lock.execute(&mut *order).await.unwrap();
    for _ in 0..3 {
        let answer = s.delete(user, PASSWORD).await;
        assert_eq!(answer, Err(DeletionError::Unavailable));
        assert_eq!(s.calls(), 1);
    }
    order.rollback().await.unwrap();
    assert_eq!(dump(&pool).await, stored);
    assert_eq!(s.delete(user, PASSWORD).await, Ok(()));
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_user_without_an_account_is_not_deleted(pool: PgPool) {
    let s = Setup::new(&pool).await;
    let other = codes::Setup::new(&pool, LIMITS).await;
    let user = other.user().await;
    let password = Password::enter(PASSWORD).unwrap();
    let hash = s.hasher.hash(password).await.unwrap();
    let update = "UPDATE users SET password_hash = $2 WHERE id = $1";
    let update = sqlx::query(update)
        .bind(user.0.as_uuid())
        .bind(hash.reveal());
    update.execute(&pool).await.unwrap();
    let caller = s.sign_in(user).await.unwrap();
    let stored = dump(&pool).await;
    let answer = s.delete(caller, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Failed));
    assert_eq!((s.calls(), dump(&pool).await), (1, stored));
    other.database.close().await;
    s.database.close().await;
}

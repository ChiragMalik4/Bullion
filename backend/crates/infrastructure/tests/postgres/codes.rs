//! Verification and reset with the real database and the real background. What is stored is
//! always read from the tables by their owner.

use std::sync::Arc;
use std::time::Duration;

use application::ports::{Background, IdGenerator as _, SessionStart, SessionStore as _};
use application::test_support::contracts::StoredCodes;
use application::test_support::fakes::{
    FakeAccessTokens, FakeCodeHasher, FixedClock, ManualClock, Point, RecordingEmails,
    SteeredBackground,
};
use application::test_support::samples::{PREPARED_HASH, at};
use application::{
    Caller, ClientNetwork, CodePorts, EmailVerificationService, PasswordResetService, RateLimiter,
    ResetError, ResetPorts, ResetRequest, SessionPorts, SessionService, VerificationError,
    VerificationPorts,
};
use domain::CodePurpose::{self, ResetPassword, VerifyEmail};
use domain::policy::{BACKGROUND_PLACES, SESSION_LIFETIME};
use domain::{PasswordHash, SessionId, UserId};
use infrastructure::{AccountLimits, Database, SystemSecrets, TokioBackground, UuidV7Generator};
use sqlx::PgPool;
use tokio::task::JoinSet;
use uuid::Uuid;

use super::contracts::{LIMITS, stored_codes};
use super::failures::Log;
use super::registration::{Constant, register, service_with};
use super::relay::{Line, Relay};
use super::sessions::new_session;
use super::{Access, column, run};

/// A server whose clock moves only when a test moves it.
#[derive(Clone)]
pub struct Setup {
    pub pool: PgPool,
    pub database: Database,
    pub clock: Arc<FixedClock>,
    emails: Arc<RecordingEmails>,
    background: TokioBackground,
    steered: SteeredBackground,
    pub verification: EmailVerificationService,
    resets: PasswordResetService,
    pub sessions: SessionService,
}

impl Setup {
    pub async fn new(pool: &PgPool, limits: AccountLimits) -> Self {
        let database = Access::new(pool).connect().await;
        Self::with(pool, database, limits)
    }

    /// Behind a line that can fail.
    async fn remote(pool: &PgPool) -> (Self, Relay) {
        let access = Access::new(pool);
        let relay = Relay::to(&access.port.to_string());
        let database = access.connect_at(relay.port.parse().unwrap()).await;
        (Self::with(pool, database, LIMITS), relay)
    }

    fn with(pool: &PgPool, database: Database, limits: AccountLimits) -> Self {
        let clock = Arc::new(FixedClock::new(at(0)));
        let store = Arc::new(database.codes(limits));
        let emails = Arc::new(RecordingEmails::default());
        let background = TokioBackground::default();
        let steered = SteeredBackground::new(Arc::new(background.clone()));
        let codes = CodePorts {
            hasher: Arc::new(FakeCodeHasher),
            secrets: Arc::new(SystemSecrets),
            ids: Arc::new(UuidV7Generator),
            sender: Some(emails.clone()),
            background: Arc::new(steered.clone()),
        };
        let limiter = Arc::new(RateLimiter::new(Arc::new(ManualClock::default())));
        let sessions = SessionPorts {
            store: Arc::new(database.sessions(limits)),
            reader: Arc::new(database.sessions(limits)),
            tokens: Arc::new(FakeAccessTokens::new(clock.clone())),
            secrets: Arc::new(SystemSecrets),
            ids: Arc::new(UuidV7Generator),
            clock: clock.clone(),
        };
        Self {
            verification: EmailVerificationService::new(VerificationPorts {
                store: store.clone(),
                codes: codes.clone(),
                clock: clock.clone(),
            }),
            resets: PasswordResetService::new(
                limiter,
                ResetPorts {
                    store,
                    passwords: Arc::new(Constant),
                    codes,
                    clock: clock.clone(),
                },
            ),
            sessions: SessionService::new(sessions),
            pool: pool.clone(),
            database,
            clock,
            emails,
            background,
            steered,
        }
    }

    /// Somebody without any code.
    pub async fn user(&self) -> User {
        let id = UuidV7Generator.new_id();
        let insert = "INSERT INTO users (id, email, password_hash, adult_declared_at,
                                         notice_version, notice_accepted_at, created_at)
                      VALUES ($1, $1 || '@example.com', '$argon2id$none', now(), 'x', now(), now())";
        let insert = sqlx::query(insert).bind(id);
        insert.execute(&self.pool).await.unwrap();
        User(UserId::from_uuid(id))
    }

    async fn stored(&self, user: User) -> StoredCodes {
        stored_codes(&self.pool, user.0).await.unwrap()
    }

    /// The codes of this purpose, and how many of them still work.
    async fn count(&self, user: User, purpose: CodePurpose) -> (usize, usize) {
        let codes = self.stored(user).await.codes;
        let codes: Vec<_> = codes.iter().filter(|c| c.purpose == purpose).collect();
        let active = codes.iter().filter(|code| code.ended_at.is_none());
        (codes.len(), active.count())
    }

    /// Waits until every place in the background is free again.
    async fn idle(&self) {
        for _ in 0..500 {
            let places: Vec<_> = (0..BACKGROUND_PLACES)
                .map_while(|_| self.background.reserve("req_idle"))
                .collect();
            if places.len() == BACKGROUND_PLACES {
                return;
            }
            drop(places);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("a place is not free again");
    }

    /// The code of the only email since the last call.
    async fn emailed(&self) -> Option<String> {
        self.idle().await;
        let mut emails = self.emails.take();
        assert!(emails.len() <= 1, "more than one email");
        emails.pop().map(|email| email.code.reveal().to_owned())
    }

    /// Ends the background work of a test that does not look at emails.
    pub async fn forget_emails(&self) {
        self.idle().await;
        self.emails.take();
    }

    /// Asks for a code for this purpose. For a reset, the answer never says what happened.
    async fn send(&self, user: User, purpose: CodePurpose) -> Result<(), VerificationError> {
        match purpose {
            VerifyEmail => {
                let sent = self.verification.resend(user.caller(), "req_send").await;
                sent.map(|_| ())
            }
            ResetPassword => {
                let sent = self
                    .resets
                    .forgot(Some(&user.address()), from(1), "req_send");
                sent.unwrap();
                Ok(())
            }
        }
    }

    pub async fn code(&self, user: User, purpose: CodePurpose) -> String {
        self.send(user, purpose).await.unwrap();
        self.emailed().await.unwrap()
    }

    pub async fn enter(&self, user: User, purpose: CodePurpose, code: &str) -> Outcome {
        match purpose {
            VerifyEmail => {
                let verified = self
                    .verification
                    .verify(user.caller(), Some(code), "req_enter");
                match verified.await {
                    Ok(_) => Outcome::Right,
                    Err(VerificationError::WrongCode) => Outcome::Wrong,
                    Err(VerificationError::Unavailable) => Outcome::Unavailable,
                    Err(VerificationError::OutcomeUnknown) => Outcome::Unknown,
                    Err(error) => panic!("{error:?}"),
                }
            }
            ResetPassword => {
                let request = ResetRequest {
                    email: Some(user.address()),
                    code: Some(code.to_owned()),
                    new_password: Some("another long secret".to_owned()),
                };
                match self.resets.reset(request, from(1), "req_enter").await {
                    Ok(()) => Outcome::Right,
                    Err(ResetError::WrongCode) => Outcome::Wrong,
                    Err(ResetError::Unavailable) => Outcome::Unavailable,
                    Err(ResetError::OutcomeUnknown) => Outcome::Unknown,
                    Err(error) => panic!("{error:?}"),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Right,
    Wrong,
    Unavailable,
    Unknown,
}

#[derive(Clone, Copy)]
pub struct User(pub UserId);

impl User {
    fn address(self) -> String {
        format!("{}@example.com", self.0)
    }

    /// Verifying does not ask for the session (M6-10).
    pub fn caller(self) -> Caller {
        Caller {
            user_id: self.0,
            session_id: SessionId::from_uuid(Uuid::nil()),
        }
    }
}

const PURPOSES: [CodePurpose; 2] = [VerifyEmail, ResetPassword];

fn from(client: u8) -> ClientNetwork {
    ClientNetwork::of([192, 0, 2, client].into())
}

/// Another code of six digits.
fn not(code: &str) -> &'static str {
    if code == "999999" { "888888" } else { "999999" }
}

/// More requests than connections. The limits hold for a second server, too.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_twenty_guesses_at_once_five_count(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    for purpose in PURPOSES {
        let user = s.user().await;
        let code = s.code(user, purpose).await;
        let mut tasks = JoinSet::new();
        for _ in 0..20 {
            let (s, wrong) = (s.clone(), not(&code));
            tasks.spawn(async move { s.enter(user, purpose, wrong).await });
        }
        assert_eq!(tasks.join_all().await, [Outcome::Wrong; 20]);
        assert_eq!(s.stored(user).await.wrong.len(), 5);
        assert_eq!(s.enter(user, purpose, &code).await, Outcome::Wrong);
        let second = Setup::new(&pool, LIMITS).await;
        assert_eq!(second.enter(user, purpose, &code).await, Outcome::Wrong);
        assert_eq!(s.stored(user).await.wrong.len(), 5);
        second.database.close().await;
    }
    s.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_twenty_right_codes_at_once_one_is_used(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    for purpose in PURPOSES {
        let user = s.user().await;
        let code = s.code(user, purpose).await;
        let mut tasks = JoinSet::new();
        for _ in 0..20 {
            let (s, code) = (s.clone(), code.clone());
            tasks.spawn(async move { s.enter(user, purpose, &code).await });
        }
        let results = tasks.join_all().await;
        let right = results.iter().filter(|r| **r == Outcome::Right).count();
        // Whoever is verified already is told so.
        assert_eq!(right, if purpose == VerifyEmail { 20 } else { 1 });
        let stored = s.stored(user).await;
        assert_eq!((stored.records.len(), stored.wrong.len()), (1, 0));
    }
    s.database.close().await;
}

/// For both purposes together.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_twenty_wishes_at_once_one_gets_a_code(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    let user = s.user().await;
    let mut tasks = JoinSet::new();
    for index in 0..20 {
        let s = s.clone();
        tasks.spawn(async move { s.send(user, PURPOSES[index % 2]).await });
    }
    tasks.join_all().await;
    s.emailed().await.unwrap();
    assert_eq!(s.stored(user).await.codes.len(), 1);
    s.database.close().await;
}

/// Neither another code nor another server gives new attempts.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn another_code_and_a_restart_reset_no_attempt(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    for purpose in PURPOSES {
        s.clock.set(at(0));
        let user = s.user().await;
        let first = s.code(user, purpose).await;
        for _ in 0..4 {
            assert_eq!(s.enter(user, purpose, not(&first)).await, Outcome::Wrong);
        }
        s.clock.set(at(60));
        let second = s.code(user, purpose).await;
        assert_eq!(s.enter(user, purpose, not(&second)).await, Outcome::Wrong);
        assert_eq!(s.enter(user, purpose, &second).await, Outcome::Wrong);
        let restarted = Setup::new(&pool, LIMITS).await;
        restarted.clock.set(at(120));
        assert_eq!(
            restarted.enter(user, purpose, &second).await,
            Outcome::Wrong
        );
        let third = restarted.code(user, purpose).await;
        assert_eq!(restarted.enter(user, purpose, &third).await, Outcome::Wrong);
        assert_eq!(s.stored(user).await.wrong.len(), 5);
        restarted.clock.set(at(3_600));
        let fourth = restarted.code(user, purpose).await;
        assert_eq!(
            restarted.enter(user, purpose, &fourth).await,
            Outcome::Right
        );
        restarted.database.close().await;
    }
    s.database.close().await;
}

pub fn prepared() -> PasswordHash {
    PasswordHash::from_stored(PREPARED_HASH.to_owned())
}

async fn sign_in(s: &Setup, user: User) -> (SessionId, domain::RefreshToken) {
    let (session, token) = new_session(0);
    let store = s.database.sessions(LIMITS);
    let started = store.start(user.0, &prepared(), &session).await;
    assert_eq!(started, Ok(SessionStart::Started));
    (session.id, token)
}

const LIVE: &str = "SELECT count(*)::text FROM auth_sessions WHERE revoked_at IS NULL";

/// The login was first and has not ended: the reset waits for it and ends its session.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_reset_ends_a_session_whose_login_was_a_moment_earlier(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let code = s.code(user, ResetPassword).await;
    let mut login = pool.begin().await.unwrap();
    let share = "SELECT id FROM users WHERE password_hash = '$argon2id$none' FOR SHARE";
    sqlx::query(share).execute(&mut *login).await.unwrap();
    let insert = "INSERT INTO auth_sessions (id, user_id, created_at, last_used_at, expires_at)
                  VALUES (gen_random_uuid(), $1, $2, $2, $3)";
    let insert = sqlx::query(insert).bind(user.0.as_uuid()).bind(at(0));
    let insert = insert.bind(at(0) + SESSION_LIFETIME);
    insert.execute(&mut *login).await.unwrap();
    let reset = tokio::spawn({
        let s = s.clone();
        async move { s.enter(user, ResetPassword, &code).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!reset.is_finished(), "it did not wait for the login");
    login.commit().await.unwrap();
    assert_eq!(reset.await.unwrap(), Outcome::Right);
    assert_eq!(column(&pool, LIVE).await, ["0"]);
    s.database.close().await;
}

/// Somebody signs out: they hold their session and still need the user for the audit entry.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_reset_and_a_session_that_ends_do_not_wait_for_each_other(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let code = s.code(user, ResetPassword).await;
    // Made in the order of their IDs.
    let (low, high) = (sign_in(&s, user).await.0, sign_in(&s, user).await.0);
    assert!(low.as_uuid() < high.as_uuid());
    let mut other = pool.begin().await.unwrap();
    let lock = "SELECT id FROM auth_sessions WHERE id = $1 FOR UPDATE";
    let first = sqlx::query(lock).bind(low.as_uuid());
    first.execute(&mut *other).await.unwrap();
    let reset = tokio::spawn({
        let s = s.clone();
        async move { s.enter(user, ResetPassword, &code).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!reset.is_finished(), "it did not wait for the session");
    // The other one, and then the entry. Neither is held by the reset.
    let second = sqlx::query(lock).bind(high.as_uuid());
    second.execute(&mut *other).await.unwrap();
    let entry =
        "INSERT INTO audit_log (id, actor_user_id, session_id, action, request_id, created_at)
                 VALUES (gen_random_uuid(), $1, $2, 'SESSION_REVOKED', 'req_x', now())";
    let entry = sqlx::query(entry)
        .bind(user.0.as_uuid())
        .bind(low.as_uuid());
    entry.execute(&mut *other).await.unwrap();
    other.commit().await.unwrap();
    assert_eq!(reset.await.unwrap(), Outcome::Right);
    assert_eq!(column(&pool, LIVE).await, ["0"]);
    s.database.close().await;
}

/// Everything that can happen to a user at once. A deadlock would make one of them fail.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn no_session_of_the_old_password_survives_whatever_happens_at_once(pool: PgPool) {
    let s = Setup::new(&pool, AccountLimits::default()).await;
    let mut started = 0;
    for _ in 0..25 {
        let user = s.user().await;
        let reset = s.code(user, ResetPassword).await;
        s.clock.set(at(60));
        let verify = s.code(user, VerifyEmail).await;
        let (one, first_token) = sign_in(&s, user).await;
        let (two, _) = sign_in(&s, user).await;
        let (_, third_token) = sign_in(&s, user).await;
        let caller = |session_id| Caller {
            user_id: user.0,
            session_id,
        };
        let login = async {
            let (session, _) = new_session(60);
            let store = s.database.sessions(LIMITS);
            store.start(user.0, &prepared(), &session).await.unwrap()
        };
        let (changed, verified, login, ended, other_ended, refreshed, signed_out) = tokio::join!(
            s.enter(user, ResetPassword, &reset),
            s.enter(user, VerifyEmail, &verify),
            login,
            s.sessions.end(caller(one), two, "req_end"),
            s.sessions.end(caller(two), one, "req_end"),
            s.sessions.refresh(third_token.reveal(), "req_refresh"),
            s.sessions.logout(caller(one), "req_logout"),
        );
        assert_eq!((changed, verified), (Outcome::Right, Outcome::Right));
        use application::SessionError::Unauthenticated;
        for ended in [ended, other_ended] {
            assert!(matches!(ended, Ok(()) | Err(Unauthenticated)), "{ended:?}");
        }
        assert!(
            matches!(refreshed, Ok(_) | Err(Unauthenticated)),
            "{refreshed:?}"
        );
        assert_eq!(signed_out, Ok(()));
        started += usize::from(login == SessionStart::Started);
        assert_eq!(column(&pool, LIVE).await, ["0"]);
        let late = s.sessions.refresh(first_token.reveal(), "req_late").await;
        assert_eq!(late.unwrap_err(), Unauthenticated);
        s.clock.set(at(0));
    }
    println!("{started} of 25 logins were earlier than the reset");
    s.database.close().await;
}

/// The commit is lost on its way, or its answer is. The answer is the same for a right and a
/// wrong code, nothing is sent, and nothing is repeated.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn after_an_unknown_outcome_the_old_or_the_new_state_is_stored(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    for (line, is_stored) in [(Line::LosesCommit, false), (Line::LosesAnswer, true)] {
        for purpose in PURPOSES {
            s.clock.set(at(0));
            let user = s.user().await;
            let old = s.code(user, purpose).await;
            s.clock.set(at(60));
            relay.set(line);
            let sent = s.send(user, purpose).await;
            if purpose == VerifyEmail {
                assert_eq!(sent, Err(VerificationError::OutcomeUnknown), "{line:?}");
            }
            assert_eq!(s.emailed().await, None, "{line:?}");
            assert_eq!(relay.line(), Line::Closed, "{line:?}");
            relay.set(Line::Works);
            // Longer than a repetition would take.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let codes = if is_stored { (2, 1) } else { (1, 1) };
            assert_eq!(s.count(user, purpose).await, codes, "{line:?}");
            let expected = if is_stored {
                Outcome::Wrong
            } else {
                Outcome::Right
            };
            let code = if is_stored {
                assert_eq!(s.enter(user, purpose, &old).await, expected);
                s.clock.set(at(120));
                s.code(user, purpose).await
            } else {
                old
            };

            let before = s.stored(user).await;
            relay.set(line);
            let answer = s.enter(user, purpose, not(&code)).await;
            assert_eq!(answer, Outcome::Unknown, "{line:?}");
            relay.set(Line::Works);
            let after = s.stored(user).await;
            let counted = after.wrong.len() - before.wrong.len();
            assert_eq!(counted, usize::from(is_stored), "{line:?}");

            relay.set(line);
            let answer = s.enter(user, purpose, &code).await;
            assert_eq!(answer, Outcome::Unknown, "{line:?}");
            relay.set(Line::Works);
            let records = s.stored(user).await.records.len();
            assert_eq!(records, usize::from(is_stored), "{line:?}");
            // Repeating it is safe. Only after a reset the answer can mislead.
            let again = s.enter(user, purpose, &code).await;
            let misleads = is_stored && purpose == ResetPassword;
            assert_eq!(
                again,
                if misleads {
                    Outcome::Wrong
                } else {
                    Outcome::Right
                }
            );
            assert_eq!(s.stored(user).await.records.len(), 1);
        }
    }
    s.database.close().await;
}

/// One statement after the other is refused. What the statements before it changed is undone,
/// and the log names the step but nothing secret.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failure_at_any_statement_leaves_the_state_before(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    let verify = s.code(user, VerifyEmail).await;
    s.clock.set(at(60));
    let reset = s.code(user, ResetPassword).await;
    sign_in(&s, user).await;
    s.clock.set(at(120));
    let before = s.stored(user).await;
    let live = async || column(&pool, LIVE).await;
    for (purpose, code, table, rule) in [
        (VerifyEmail, None, "email_codes", "ended_at IS NULL"),
        (
            VerifyEmail,
            None,
            "email_codes",
            "created_at < '2024-10-04 00:02:00Z'",
        ),
        (ResetPassword, None, "email_codes", "ended_at IS NULL"),
        (
            VerifyEmail,
            Some(not(&verify)),
            "wrong_email_codes",
            "false",
        ),
        (
            ResetPassword,
            Some(not(&reset)),
            "wrong_email_codes",
            "false",
        ),
        (
            VerifyEmail,
            Some(&*verify),
            "email_codes",
            "ended_at IS NULL",
        ),
        (
            VerifyEmail,
            Some(&*verify),
            "users",
            "email_verified_at IS NULL",
        ),
        (VerifyEmail, Some(&*verify), "audit_log", "false"),
        (
            ResetPassword,
            Some(&*reset),
            "email_codes",
            "ended_at IS NULL",
        ),
        (
            ResetPassword,
            Some(&*reset),
            "users",
            "password_hash = '$argon2id$none'",
        ),
        (
            ResetPassword,
            Some(&*reset),
            "auth_sessions",
            "revoked_at IS NULL",
        ),
        (ResetPassword, Some(&*reset), "audit_log", "false"),
    ] {
        let refuse = format!("ALTER TABLE {table} ADD CONSTRAINT planned CHECK ({rule}) NOT VALID");
        run(&pool, &refuse).await.unwrap();
        let log = Log::default();
        let guard = tracing::subscriber::set_default(log.clone());
        match code {
            Some(code) => {
                let answer = s.enter(user, purpose, code).await;
                assert_eq!(answer, Outcome::Unavailable, "{table}: {rule}");
            }
            None => {
                let sent = s.send(user, purpose).await;
                assert_eq!(sent.is_err(), purpose == VerifyEmail, "{table}: {rule}");
            }
        }
        assert_eq!(s.emailed().await, None);
        drop(guard);
        assert_eq!(s.stored(user).await, before, "{table}: {rule}");
        assert_eq!(live().await, ["1"], "{table}: {rule}");
        let text = log.text();
        assert!(text.contains("planned"), "{table}: {rule}: {text}");
        let address = user.address();
        for secret in [
            &*verify,
            &*reset,
            &*address,
            "Failing row",
            "another long",
            "999999",
        ] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        let allow = format!("ALTER TABLE {table} DROP CONSTRAINT planned");
        run(&pool, &allow).await.unwrap();
    }
    assert_eq!(s.enter(user, VerifyEmail, &verify).await, Outcome::Right);
    assert_eq!(s.enter(user, ResetPassword, &reset).await, Outcome::Right);
    assert_eq!(live().await, ["0"]);
    s.database.close().await;
}

async fn until(is_so: impl Fn() -> bool) {
    for _ in 0..1_000 {
        if is_so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it did not happen");
}

/// Case 4 of ADR-0010: the client leaves after PostgreSQL has the commit and before anybody
/// knows how it ended.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_client_that_leaves_during_the_commit_loses_no_code(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    let user = s.user().await;
    relay.set(Line::HoldsAnswer);
    let request = tokio::spawn({
        let s = s.clone();
        async move { s.send(user, VerifyEmail).await }
    });
    until(|| relay.line() == Line::Held).await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Stored, but not confirmed.
    assert_eq!(s.count(user, VerifyEmail).await, (1, 1));
    assert!(s.emails.sent().is_empty());
    relay.set(Line::Works);
    let code = s.emailed().await.unwrap();
    assert_eq!(s.enter(user, VerifyEmail, &code).await, Outcome::Right);

    let background = Arc::new(s.steered.clone());
    let service = service_with(&s.database, LIMITS, s.emails.clone(), background);
    relay.set(Line::HoldsAnswer);
    let request = tokio::spawn(async move { register(&service, "new@example.com").await });
    until(|| relay.line() == Line::Held).await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    assert!(s.emails.sent().is_empty());
    relay.set(Line::Works);
    s.emailed().await.unwrap();
    let stored = "SELECT u.email FROM users u JOIN email_codes c ON c.user_id = u.id
                  WHERE c.ended_at IS NULL";
    assert_eq!(column(&pool, stored).await, ["new@example.com"]);
    s.database.close().await;
}

/// Cases 6b to 6f and 7 of ADR-0010, with the state of the real database. In 6c, the commit is
/// lost, or PostgreSQL has it when the task panics.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_panic_at_any_point_leaves_the_old_or_the_new_code(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    for (point, line, is_stored, emails) in [
        (Point::BeforeCommit, Line::Works, false, 0),
        (Point::DuringCommit, Line::LosesCommit, false, 0),
        (Point::DuringCommit, Line::Works, true, 0),
        (Point::AfterCommit, Line::Works, true, 0),
        (Point::BeforeSending, Line::Works, true, 0),
        (Point::Sending, Line::Works, true, 1),
        (Point::AfterHandover, Line::Works, true, 1),
    ] {
        for purpose in PURPOSES {
            s.clock.set(at(0));
            let user = s.user().await;
            let old = s.code(user, purpose).await;
            s.clock.set(at(60));
            s.steered.panic_at(point);
            relay.set(line);
            let request = tokio::spawn({
                let s = s.clone();
                async move { s.send(user, purpose).await }
            });
            let answer = request.await.ok();
            let expected = match point {
                Point::AfterHandover => None,
                Point::BeforeSending | Point::Sending => Some(Ok(())),
                _ if purpose == ResetPassword => Some(Ok(())),
                _ => Some(Err(VerificationError::OutcomeUnknown)),
            };
            assert_eq!(answer, expected, "{point:?} {purpose:?}");
            s.idle().await;
            until(|| relay.line() == Line::Works || relay.line() == Line::Closed).await;
            relay.set(Line::Works);
            // PostgreSQL may still be busy with a commit whose connection was dropped.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let codes = if is_stored { (2, 1) } else { (1, 1) };
            assert_eq!(s.count(user, purpose).await, codes, "{point:?} {line:?}");
            let mut sent = s.emails.take();
            assert_eq!(sent.len(), emails, "{point:?}");
            let new = sent.pop().map(|email| email.code.reveal().to_owned());

            let old_works = s.enter(user, purpose, &old).await == Outcome::Right;
            assert_eq!(old_works, !is_stored, "{point:?}");
            if is_stored {
                let code = match new {
                    Some(code) => code,
                    None => {
                        s.clock.set(at(120));
                        s.code(user, purpose).await
                    }
                };
                assert_eq!(s.enter(user, purpose, &code).await, Outcome::Right);
            }
        }
    }
    s.database.close().await;
}

/// A registration has no old code: either everything is stored or nobody.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_panic_at_any_point_leaves_a_user_with_a_code_or_nobody(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    let background = Arc::new(s.steered.clone());
    let service = service_with(&s.database, LIMITS, s.emails.clone(), background);
    let mut users = 0;
    for (index, (point, line, is_stored, emails)) in [
        (Point::BeforeHandover, Line::Works, false, 0),
        (Point::BeforeCommit, Line::Works, false, 0),
        (Point::DuringCommit, Line::LosesCommit, false, 0),
        (Point::DuringCommit, Line::Works, true, 0),
        (Point::AfterCommit, Line::Works, true, 0),
        (Point::BeforeSending, Line::Works, true, 0),
        (Point::Sending, Line::Works, true, 1),
        (Point::AfterHandover, Line::Works, true, 1),
    ]
    .into_iter()
    .enumerate()
    {
        s.steered.panic_at(point);
        relay.set(line);
        let service = service.clone();
        let request = tokio::spawn(async move {
            let email = format!("user{index}@example.com");
            register(&service, &email).await.map(|_| ())
        });
        let is_registered = request.await.ok().map(|result| result.is_ok());
        let expected = match point {
            Point::BeforeHandover | Point::AfterHandover => None,
            _ => Some(matches!(point, Point::BeforeSending | Point::Sending)),
        };
        assert_eq!(is_registered, expected, "{point:?}");
        s.idle().await;
        // A COMMIT that is to be lost may still be on its way to the relay.
        until(|| relay.line() == Line::Works || relay.line() == Line::Closed).await;
        relay.set(Line::Works);
        tokio::time::sleep(Duration::from_millis(200)).await;
        users += usize::from(is_stored);
        for table in [
            "SELECT count(*)::text FROM users",
            "SELECT count(*)::text FROM email_codes",
            "SELECT count(*)::text FROM accounts",
        ] {
            assert_eq!(column(&pool, table).await, [users.to_string()], "{point:?}");
        }
        assert_eq!(s.emails.take().len(), emails, "{point:?}");
    }
    s.database.close().await;
}

/// `forgot` panics after the handover and before its answer, for a known and an unknown
/// address. The task goes on from before its first question.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_task_survives_the_panic_of_its_request(pool: PgPool) {
    let (s, relay) = Setup::remote(&pool).await;
    for (line, is_stored, emails) in [
        (Line::Works, true, 1),
        (Line::LosesCommit, false, 0),
        (Line::LosesAnswer, true, 0),
    ] {
        s.clock.set(at(0));
        let user = s.user().await;
        let old = s.code(user, ResetPassword).await;
        s.clock.set(at(60));
        for is_known in [false, true] {
            s.steered.hold_at(Point::BeforePreparing);
            s.steered.panic_at(Point::AfterHandover);
            s.steered.take_reached();
            let resets = s.resets.clone();
            let email = if is_known {
                user.address()
            } else {
                "nobody@example.com".to_owned()
            };
            let request =
                tokio::spawn(async move { resets.forgot(Some(&email), from(1), "req_1") });
            assert!(request.await.unwrap_err().is_panic());
            until(|| s.steered.has_reached(Point::BeforePreparing)).await;
            assert_eq!(s.count(user, ResetPassword).await, (1, 1));
            relay.set(if is_known { line } else { Line::Works });
            s.steered.release(Point::BeforePreparing);
            s.idle().await;
            let reached = s.steered.take_reached();
            let runs = reached.iter().filter(|p| **p == Point::BeforePreparing);
            assert_eq!(runs.count(), 1);
            if !is_known {
                assert!(s.emails.take().is_empty());
            }
        }
        relay.set(Line::Works);
        let codes = if is_stored { (2, 1) } else { (1, 1) };
        assert_eq!(s.count(user, ResetPassword).await, codes, "{line:?}");
        let mut sent = s.emails.take();
        assert_eq!(sent.len(), emails, "{line:?}");
        if let Some(email) = sent.pop() {
            assert_eq!(s.enter(user, ResetPassword, &old).await, Outcome::Wrong);
            let code = email.code.reveal();
            assert_eq!(s.enter(user, ResetPassword, code).await, Outcome::Right);
        }
    }
    s.database.close().await;
}

/// The server stops after the commit and before the email is sent, or the delivery fails.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_lost_email_counts_and_is_not_sent_later(pool: PgPool) {
    for is_stopped in [false, true] {
        for purpose in PURPOSES {
            let s = Setup::new(&pool, LIMITS).await;
            let user = s.user().await;
            let old = s.code(user, purpose).await;
            s.clock.set(at(60));
            if is_stopped {
                s.steered.take_reached();
                s.steered.hold_at(Point::BeforeSending);
                s.send(user, purpose).await.unwrap();
                until(|| s.steered.has_reached(Point::BeforeSending)).await;
                assert_eq!(s.background.stop().await, 1);
            } else {
                s.emails.set_broken(true);
                s.send(user, purpose).await.unwrap();
            }
            assert_eq!(s.emailed().await, None);
            assert_eq!(s.emails.take_refused(), usize::from(!is_stopped));
            s.database.close().await;

            let s = Setup::new(&pool, LIMITS).await;
            s.clock.set(at(119));
            assert_eq!(s.count(user, purpose).await, (2, 1));
            assert_eq!(s.enter(user, purpose, &old).await, Outcome::Wrong);
            let _too_soon = s.send(user, purpose).await;
            assert_eq!(s.emailed().await, None);
            s.clock.set(at(120));
            let next = s.code(user, purpose).await;
            assert_eq!(s.enter(user, purpose, &next).await, Outcome::Right);
            s.database.close().await;
        }
    }
}

/// A server that stops during the preparation rolls back.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_server_that_stops_before_the_commit_stores_nothing(pool: PgPool) {
    let s = Setup::new(&pool, LIMITS).await;
    let user = s.user().await;
    s.steered.hold_at(Point::BeforeCommit);
    let request = tokio::spawn({
        let s = s.clone();
        async move { s.send(user, VerifyEmail).await }
    });
    until(|| s.steered.has_reached(Point::BeforeCommit)).await;
    assert_eq!(s.background.stop().await, 1);
    let answer = request.await.unwrap();
    assert_eq!(answer, Err(VerificationError::OutcomeUnknown));
    s.database.close().await;
    assert_eq!(s.count(user, VerifyEmail).await, (0, 0));
    assert!(s.emails.sent().is_empty());
}

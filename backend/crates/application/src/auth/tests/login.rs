use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use domain::policy::{ACCESS_TOKEN_LIFETIME, LOGINS_WAITING, SESSION_LIFETIME};
use domain::{DeviceLabel, SessionId, UserId};
use tokio::task::{JoinHandle, yield_now};
use tokio::time::timeout;

use super::recorder::Recorder;
use super::{Fixture, NoSecrets, PASSWORD};
use crate::ports::{AccessTokens as _, PasswordHasherError, SecretGenerator as _};
use crate::test_support::fakes::{CommitFault, ManualClock, RecordingPause, SequentialSecrets};
use crate::test_support::samples::at;
use crate::{
    ClientNetwork, FieldProblem, LoginError, LoginPorts, LoginRequest, LoginService, RateLimiter,
    Registered, RequestField, SignedIn,
};

const ASHA: &str = "asha@example.com";
const NOBODY: &str = "nobody@example.com";
const WRONG: &str = "not the right secret";

/// A registered user, and the login with everything that it uses in one record.
struct Setup {
    base: Fixture,
    first: Registered,
    ports: Arc<Recorder>,
    time: Arc<ManualClock>,
    login: LoginService,
}

impl Setup {
    async fn new() -> Self {
        Self::with(Fixture::new(), RecordingPause::open()).await
    }

    /// Every login that has to wait does so until the test ends all of them.
    async fn with_closed_pause() -> Self {
        Self::with(Fixture::new(), RecordingPause::closed()).await
    }

    async fn with(base: Fixture, pause: RecordingPause) -> Self {
        let first = base.register("Asha@Example.com").await.unwrap();
        let (store, passwords) = (base.store.clone(), base.passwords.clone());
        let ports = Arc::new(Recorder::new(store, passwords, pause));
        let time = Arc::new(ManualClock::default());
        let limiter = Arc::new(RateLimiter::new(time.clone()));
        let login = LoginService::new(
            limiter,
            LoginPorts {
                credentials: ports.clone(),
                sessions: ports.clone(),
                passwords: ports.clone(),
                pause: ports.clone(),
                tokens: base.tokens.clone(),
                secrets: base.secrets.clone(),
                ids: base.ids.clone(),
                clock: base.clock.clone(),
            },
        );
        Self {
            base,
            first,
            ports,
            time,
            login,
        }
    }

    async fn login(&self, client: u8, email: &str, password: &str) -> Result<SignedIn, LoginError> {
        self.login
            .login(request(email, password), from(client))
            .await
    }

    /// Wrong passwords for an address, each from a network of its own.
    async fn fail(&self, email: &str, networks: std::ops::Range<u8>) {
        for client in networks {
            let error = self.login(client, email, WRONG).await.unwrap_err();
            assert_eq!(error, LoginError::WrongCredentials);
        }
    }

    fn spawn(&self, client: u8) -> JoinHandle<Result<SignedIn, LoginError>> {
        let login = self.login.clone();
        let request = request(ASHA, WRONG);
        tokio::spawn(async move { login.login(request, from(client)).await })
    }

    fn sessions(&self) -> usize {
        self.base.store.sessions().len()
    }
}

fn from(client: u8) -> ClientNetwork {
    ClientNetwork::of(IpAddr::V4(Ipv4Addr::new(192, 0, 2, client)))
}

fn request(email: &str, password: &str) -> LoginRequest {
    LoginRequest {
        email: Some(email.to_owned()),
        password: Some(password.to_owned()),
        device_label: None,
    }
}

/// Lets every spawned task go as far as it can.
async fn settle() {
    for _ in 0..10 {
        yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_user_signs_in_on_a_second_device() {
    let s = Setup::new().await;
    s.base.clock.set(at(60));
    let mut request = request("ASHA@example.com", PASSWORD);
    request.device_label = Some("Pixel 9".to_owned());
    let SignedIn { user, tokens } = s.login.login(request, from(1)).await.unwrap();
    assert_eq!(user, s.first.user);
    assert_eq!(tokens.access_expires_at, at(60) + ACCESS_TOKEN_LIFETIME);
    assert_eq!(tokens.refresh_expires_at, at(60) + SESSION_LIFETIME);
    assert_eq!(s.ports.take(), ["read the user", "compare", "start"]);

    let claims = s.base.tokens.verify(tokens.access_token.reveal()).unwrap();
    assert_eq!(claims.user_id, user.id);
    let stored = s.base.store.session(claims.session_id).unwrap();
    assert_eq!(stored.user_id, user.id);
    assert_eq!(stored.device_label, DeviceLabel::parse("Pixel 9").ok());
    assert_eq!((stored.created_at, stored.last_used_at), (at(60), at(60)));
    assert_eq!(stored.expires_at, tokens.refresh_expires_at);
    let hash = SequentialSecrets::default().refresh_token_hash(&tokens.refresh_token);
    assert_eq!(stored.tokens.len(), 1);
    assert_eq!(stored.tokens[0].hash, hash);

    // The session of the registration goes on.
    let first = s.first.tokens.access_token.reveal();
    let first: SessionId = s.base.tokens.verify(first).unwrap().session_id;
    assert_ne!(first, claims.session_id);
    assert!(s.base.store.session(first).unwrap().end.is_none());
}

/// Everything that a stranger could compare: answer, steps, delay and limit.
#[tokio::test(start_paused = true)]
async fn an_unknown_address_looks_like_a_wrong_password() {
    let mut seen = Vec::new();
    for email in [ASHA, NOBODY] {
        let s = Setup::new().await;
        let mut answers = Vec::new();
        for client in 0..41 {
            answers.push(s.login(client, email, WRONG).await.unwrap_err());
        }
        for _ in 0..5 {
            answers.push(s.login(200, email, WRONG).await.unwrap_err());
        }
        assert!(matches!(answers.pop(), Some(LoginError::WrongCredentials)));
        answers.push(s.login(200, email, WRONG).await.unwrap_err());
        assert!(matches!(answers.last(), Some(LoginError::TooMany(_))));
        seen.push((answers, s.ports.take(), s.ports.pause.waits()));
        assert_eq!(s.sessions(), 1);
    }
    assert_eq!(seen[0], seen[1]);
}

#[tokio::test(start_paused = true)]
async fn the_delay_comes_before_the_password_whether_it_is_right_or_not() {
    let s = Setup::new().await;
    for (failures, delay) in [(0..10, 1), (10..20, 2), (20..40, 4)] {
        s.fail(ASHA, failures).await;
        s.ports.take();
        s.login(200, ASHA, PASSWORD).await.unwrap();
        let steps = ["wait", "read the user", "compare", "start"];
        assert_eq!(s.ports.take(), steps);
        let waited = s.ports.pause.waits().pop();
        assert_eq!(waited, Some(Duration::from_secs(delay)));
    }
    s.time.advance(Duration::from_secs(15 * 60));
    s.login(200, ASHA, PASSWORD).await.unwrap();
    assert_eq!(s.ports.take(), ["read the user", "compare", "start"]);
}

#[tokio::test(start_paused = true)]
async fn one_more_than_a_hundred_waiting_logins_skips_only_the_delay() {
    let s = Setup::with_closed_pause().await;
    // None of these is delayed yet.
    s.fail(ASHA, 0..10).await;
    s.ports.take();
    let waiting: Vec<_> = (0..LOGINS_WAITING)
        .map(|i| s.spawn(100 + u8::try_from(i).unwrap()))
        .collect();
    settle().await;
    assert_eq!(s.ports.take(), vec!["wait"; 100]);

    // Not delayed, but limited like every other.
    for _ in 0..5 {
        // Waiting would last for ever here.
        let login = timeout(Duration::from_secs(60), s.login(99, ASHA, WRONG));
        let error = login.await.expect("it waits").unwrap_err();
        assert_eq!(error, LoginError::WrongCredentials);
        assert_eq!(s.ports.take(), ["read the user", "compare"]);
    }
    let error = s.login(99, ASHA, WRONG).await.unwrap_err();
    assert!(matches!(error, LoginError::TooMany(_)));
    assert_eq!(s.ports.take(), [""; 0]);

    // A cancelled login gives its place back, and the next one waits again.
    waiting[0].abort();
    settle().await;
    let next = s.spawn(98);
    settle().await;
    assert_eq!(s.ports.take(), ["wait"]);
    s.ports.pause.end_all();
    for login in waiting.into_iter().skip(1).chain([next]) {
        let error = login.await.unwrap().unwrap_err();
        assert_eq!(error, LoginError::WrongCredentials);
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_wrong_password_counts_as_a_failure() {
    let s = Setup::new().await;
    for _ in 0..6 {
        s.login(1, ASHA, PASSWORD).await.unwrap();
        *s.ports.hasher_fails.lock().unwrap() = Some(PasswordHasherError::Busy);
        let error = s.login(1, ASHA, WRONG).await.unwrap_err();
        assert_eq!(error, LoginError::Unavailable);
        *s.ports.hasher_fails.lock().unwrap() = Some(PasswordHasherError::Failed);
        let error = s.login(1, ASHA, WRONG).await.unwrap_err();
        assert_eq!(error, LoginError::Failed);
        s.base.store.fail_operation_after(0);
        let error = s.login(1, ASHA, WRONG).await.unwrap_err();
        assert_eq!(error, LoginError::Unavailable);
    }
    // Four failures, then a success, which does not make up for them.
    for _ in 0..4 {
        s.login(1, ASHA, WRONG).await.unwrap_err();
    }
    s.login(1, ASHA, PASSWORD).await.unwrap();
    s.login(1, ASHA, WRONG).await.unwrap_err();
    s.ports.take();
    let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
    assert!(matches!(error, LoginError::TooMany(_)));
    assert_eq!(s.ports.take(), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_login_stays_a_failure() {
    let s = Setup::with_closed_pause().await;
    s.fail(ASHA, 0..10).await;
    for _ in 0..5 {
        let login = s.spawn(200);
        settle().await;
        login.abort();
        assert!(login.await.unwrap_err().is_cancelled());
    }
    let error = s.login(200, ASHA, PASSWORD).await.unwrap_err();
    assert!(matches!(error, LoginError::TooMany(_)));
}

#[tokio::test(start_paused = true)]
async fn after_any_failure_nothing_is_stored_or_repeated() {
    let s = Setup::new().await;
    let steps = ["read the user", "compare", "start"];
    s.base.store.fail_next_begin();
    let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
    assert_eq!((error, s.sessions()), (LoginError::Unavailable, 1));
    assert_eq!(s.ports.take(), steps);
    s.base.store.fail_operation_after(1);
    let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
    assert_eq!((error, s.sessions()), (LoginError::Unavailable, 1));
    assert_eq!(s.ports.take(), steps);

    for (fault, sessions) in [
        (CommitFault::LostBeforeStoring, 1),
        (CommitFault::LostAfterStoring, 2),
    ] {
        s.base.store.lose_next_commit(fault);
        let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
        assert_eq!(
            (error, s.sessions()),
            (LoginError::OutcomeUnknown, sessions)
        );
        assert_eq!(s.ports.take(), steps);
    }
}

/// The answer is that of a wrong password, but the attempt was right when it was compared, so it
/// does not count as a failure.
#[tokio::test(start_paused = true)]
async fn a_password_that_changes_after_the_comparison_starts_no_session() {
    let s = Setup::new().await;
    let id = s.first.user.id;
    let hash = s.base.store.password_hash(id).unwrap();
    for _ in 0..6 {
        *s.ports.resets_password.lock().unwrap() = Some("another-hash".to_owned());
        s.ports.take();
        let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
        assert_eq!(error, LoginError::WrongCredentials);
        assert_eq!(s.ports.take(), ["read the user", "compare", "start"]);
        assert_eq!(s.sessions(), 1);
        s.base.store.set_password_hash(id, hash.reveal());
    }
    s.login(1, ASHA, PASSWORD).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_user_who_is_deleted_meanwhile_is_nobody() {
    let s = Setup::new().await;
    let id: UserId = s.first.user.id;
    s.base.store.remove_user(id);
    let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
    assert_eq!(error, LoginError::WrongCredentials);
    assert_eq!(s.sessions(), 1);
}

#[tokio::test(start_paused = true)]
async fn without_secrets_no_session_starts() {
    // Only the login has none; somebody must be registered before.
    let mut base = Fixture::new();
    base.secrets = Arc::new(NoSecrets);
    let s = Setup::with(base, RecordingPause::open()).await;
    let error = s.login(1, ASHA, PASSWORD).await.unwrap_err();
    assert_eq!(error, LoginError::Failed);
    assert_eq!(s.ports.take(), ["read the user", "compare"]);
}

#[tokio::test(start_paused = true)]
async fn every_wrong_field_is_reported_at_once_and_counts_for_no_limit() {
    use FieldProblem::*;
    use RequestField::{DeviceLabel, Email, Password};

    let s = Setup::new().await;
    let wrong = LoginRequest {
        email: Some("asha".to_owned()),
        password: Some("x".repeat(129)),
        device_label: Some(" Pixel".to_owned()),
    };
    for (request, expected) in [
        (
            LoginRequest::default(),
            vec![(Email, Required), (Password, Required)],
        ),
        (
            wrong,
            vec![
                (Email, Invalid),
                (Password, TooLong),
                (DeviceLabel, Invalid),
            ],
        ),
    ] {
        for _ in 0..6 {
            let error = s.login.login(request.clone(), from(1)).await.unwrap_err();
            let LoginError::Invalid(errors) = error else {
                panic!("{error:?}");
            };
            let found: Vec<_> = errors.iter().map(|e| (e.field, e.problem)).collect();
            assert_eq!(found, expected);
        }
    }
    assert_eq!(s.ports.take(), [""; 0]);
    // Could not be chosen, but may well be tried.
    for password in ["", "short", "passwordpassword"] {
        let error = s.login(1, ASHA, password).await.unwrap_err();
        assert_eq!(error, LoginError::WrongCredentials);
    }
}

/// The label neither replaces a session nor makes anything easier.
#[tokio::test(start_paused = true)]
async fn a_known_label_changes_nothing() {
    let s = Setup::new().await;
    let labelled = |password: &str| LoginRequest {
        device_label: Some("Pixel 9".to_owned()),
        ..request(ASHA, password)
    };
    for sessions in [2, 3] {
        s.login.login(labelled(PASSWORD), from(1)).await.unwrap();
        assert_eq!(s.sessions(), sessions);
        assert_eq!(s.ports.take(), ["read the user", "compare", "start"]);
    }
    for _ in 0..5 {
        let error = s.login.login(labelled(WRONG), from(1)).await.unwrap_err();
        assert_eq!(error, LoginError::WrongCredentials);
    }
    let error = s
        .login
        .login(labelled(PASSWORD), from(1))
        .await
        .unwrap_err();
    assert!(matches!(error, LoginError::TooMany(_)));
    assert!(s.base.store.sessions().iter().all(|s| s.end.is_none()));
}

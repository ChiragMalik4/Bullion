//! The deletion together with the login, as the server connects them.

use std::pin::Pin;
use std::sync::Mutex;

use domain::policy::LOGINS_WAITING;
use domain::{AuditEntryId, EmailAddress, SessionId};
use time::OffsetDateTime;
use tokio::task::{JoinHandle, JoinSet, yield_now};

use super::*;
use crate::TooMany;
use crate::ports::{
    Clock as _, Credentials, Deletion, DeletionOrder, NewUser, OwnCredentialReader, Pause,
    RepositoryError, SessionRecord, SessionStore, SessionToEnd, UserDeletion, UserDeletionError,
};
use crate::test_support::fakes::RecordingPause;

const ASHA: &str = "asha@example.com";
const RAVI: &str = "ravi@example.com";
const WRONG: &str = "not the right secret";
const NOTHING: [&str; 0] = [];
const REFUSED_BY_THE_PASSWORD: [&str; 2] = ["read", "compare"];
const COMPLETE: [&str; 3] = ["read", "compare", "delete"];

type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
type Answer = Result<(), DeletionError>;

/// Notes what is used, in one list. The login uses the same hasher and the same pause.
struct Ports {
    store: InMemoryStore,
    passwords: Arc<dyn PasswordHasher>,
    pause: RecordingPause,
    events: Mutex<Vec<&'static str>>,
    read: Mutex<Vec<UserId>>,
    orders: Mutex<Vec<Order>>,
    /// The next one fails with this.
    read_fails: Mutex<Option<RepositoryError>>,
    hasher_fails: Mutex<Option<PasswordHasherError>>,
    deletion_fails: Mutex<Option<UserDeletionError>>,
    /// Happens while the next password is compared.
    meanwhile: Mutex<Option<Work>>,
}

/// A copy of a [`DeletionOrder`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct Order {
    user_id: UserId,
    session_id: SessionId,
    compared: String,
    entry_id: AuditEntryId,
    now: OffsetDateTime,
}

impl Ports {
    fn note(&self, event: &'static str) {
        self.events.lock().unwrap().push(event);
    }

    /// Everything since the last call.
    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

#[async_trait]
impl OwnCredentialReader for Ports {
    async fn find_own(&self, user_id: UserId) -> Result<Option<Credentials>, RepositoryError> {
        self.note("read");
        self.read.lock().unwrap().push(user_id);
        let planned = self.read_fails.lock().unwrap().take();
        match planned {
            Some(error) => Err(error),
            None => self.store.find_own(user_id).await,
        }
    }
}

#[async_trait]
impl PasswordHasher for Ports {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        self.passwords.hash(password).await
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        self.note("compare");
        // Every other request that has begun can go on before this ends.
        yield_now().await;
        let planned = self.hasher_fails.lock().unwrap().take();
        let work = self.meanwhile.lock().unwrap().take();
        let checked = match planned {
            Some(error) => Err(error),
            None => self.passwords.verify(password, stored).await,
        };
        if let Some(work) = work {
            work.await;
        }
        checked
    }
}

#[async_trait]
impl Pause for Ports {
    async fn wait(&self, time: Duration) {
        self.note("wait");
        self.pause.wait(time).await;
    }
}

#[async_trait]
impl UserDeletion for Ports {
    async fn delete(&self, order: &DeletionOrder<'_>) -> Result<Deletion, UserDeletionError> {
        self.note("delete");
        self.orders.lock().unwrap().push(Order {
            user_id: order.user_id,
            session_id: order.session_id,
            compared: order.compared.reveal().to_owned(),
            entry_id: order.entry_id,
            now: order.now,
        });
        let planned = self.deletion_fails.lock().unwrap().take();
        match planned {
            Some(error) => Err(error),
            None => self.store.delete(order).await,
        }
    }
}

struct Setup {
    base: Fixture,
    ports: Arc<Ports>,
    time: Arc<ManualClock>,
    login: LoginService,
    deletion: UserDeletionService,
    asha: Caller,
    ravi: Caller,
}

impl Setup {
    async fn new() -> Self {
        Self::with(RecordingPause::open()).await
    }

    async fn with(pause: RecordingPause) -> Self {
        let base = Fixture::new();
        let mut callers = Vec::new();
        for email in ["Asha@Example.com", "ravi@example.com"] {
            let tokens = base.register(email).await.unwrap().tokens;
            let claims = base.tokens.verify(tokens.access_token.reveal()).unwrap();
            callers.push(Caller {
                user_id: claims.user_id,
                session_id: claims.session_id,
            });
        }
        let ports = Arc::new(Ports {
            store: base.store.clone(),
            passwords: base.passwords.clone(),
            pause,
            events: Mutex::default(),
            read: Mutex::default(),
            orders: Mutex::default(),
            read_fails: Mutex::default(),
            hasher_fails: Mutex::default(),
            deletion_fails: Mutex::default(),
            meanwhile: Mutex::default(),
        });
        let time = Arc::new(ManualClock::default());
        let login = LoginService::new(
            Arc::new(RateLimiter::new(time.clone())),
            LoginPorts {
                credentials: Arc::new(base.store.clone()),
                sessions: Arc::new(base.store.clone()),
                passwords: ports.clone(),
                pause: ports.clone(),
                tokens: base.tokens.clone(),
                secrets: base.secrets.clone(),
                ids: base.ids.clone(),
                clock: base.clock.clone(),
            },
        );
        let deletion = UserDeletionService::new(
            &login,
            DeletionPorts {
                credentials: ports.clone(),
                deletion: ports.clone(),
                ids: base.ids.clone(),
                clock: base.clock.clone(),
            },
        );
        Self {
            asha: callers[0],
            ravi: callers[1],
            base,
            ports,
            time,
            login,
            deletion,
        }
    }

    async fn delete(&self, client: u8, caller: Caller, password: &str) -> Answer {
        let deletion = self.deletion.delete(caller, Some(password), from(client));
        deletion.await
    }

    async fn sign_in(&self, client: u8, email: &str, password: &str) -> Result<(), LoginError> {
        let signed_in = self.login.login(credentials(email, password), from(client));
        signed_in.await.map(|_| ())
    }

    /// A wrong password for Asha, which must be compared.
    async fn guess(&self, kind: Kind, client: u8) {
        assert_eq!(self.attempt(kind, client, WRONG).await, Seen::Wrong);
    }

    /// An attempt for Asha.
    async fn attempt(&self, kind: Kind, client: u8, password: &str) -> Seen {
        attempt(
            self.login.clone(),
            self.deletion.clone(),
            self.asha,
            kind,
            client,
            password,
        )
        .await
    }

    fn spawn(&self, kind: Kind, client: u8) -> JoinHandle<Seen> {
        let (login, deletion) = (self.login.clone(), self.deletion.clone());
        tokio::spawn(attempt(login, deletion, self.asha, kind, client, WRONG))
    }

    fn meanwhile(&self, work: impl Future<Output = ()> + Send + 'static) {
        *self.ports.meanwhile.lock().unwrap() = Some(Box::pin(work));
    }

    fn exists(&self, caller: Caller) -> bool {
        self.base.store.password_hash(caller.user_id).is_some()
    }

    /// Everything of a user that the store has.
    fn stored(&self, caller: Caller) -> String {
        let id = caller.user_id;
        let store = &self.base.store;
        let sessions = store.sessions().into_iter().filter(|s| s.user_id == id);
        let registered = store.registered().into_iter().filter(|r| r.user.id == id);
        format!(
            "{:?} {:?} {:?} {:?}",
            store.codes(id),
            store.accounts_of(id),
            sessions.collect::<Vec<_>>(),
            registered.map(|r| r.watchlists).collect::<Vec<_>>(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Login,
    Deletion,
}

use Kind::{Deletion as Delete, Login};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Right,
    Wrong,
    TooMany,
}

async fn attempt(
    login: LoginService,
    deletion: UserDeletionService,
    asha: Caller,
    kind: Kind,
    client: u8,
    password: &str,
) -> Seen {
    match kind {
        Login => match login.login(credentials(ASHA, password), from(client)).await {
            Ok(_) => Seen::Right,
            Err(LoginError::WrongCredentials) => Seen::Wrong,
            Err(LoginError::TooMany(_)) => Seen::TooMany,
            Err(error) => panic!("{error:?}"),
        },
        Delete => match deletion.delete(asha, Some(password), from(client)).await {
            Ok(()) => Seen::Right,
            Err(DeletionError::WrongPassword) => Seen::Wrong,
            Err(DeletionError::TooMany(_)) => Seen::TooMany,
            Err(error) => panic!("{error:?}"),
        },
    }
}

fn from(client: u8) -> ClientNetwork {
    ClientNetwork::of(IpAddr::V4(Ipv4Addr::new(192, 0, 2, client)))
}

fn credentials(email: &str, password: &str) -> LoginRequest {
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
async fn the_right_password_deletes_the_user_of_the_token_and_nobody_else() {
    let s = Setup::new().await;
    let hash = s.base.store.password_hash(s.asha.user_id).unwrap();
    let ravi = s.stored(s.ravi);
    let entries = s.base.store.entries().len();
    // The time after the comparison, not before it.
    let clock = s.base.clock.clone();
    s.meanwhile(async move { clock.set(at(60)) });
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
    assert_eq!(s.ports.take(), COMPLETE);
    assert!(!s.exists(s.asha));
    assert_eq!(s.base.store.accounts_of(s.asha.user_id).len(), 0);
    assert_eq!(s.stored(s.ravi), ravi);

    assert_eq!(*s.ports.read.lock().unwrap(), [s.asha.user_id]);
    let orders = s.ports.orders.lock().unwrap().clone();
    let [order] = &orders[..] else {
        panic!("not exactly one order");
    };
    assert_eq!(order.user_id, s.asha.user_id);
    assert_eq!(order.session_id, s.asha.session_id);
    assert_eq!(order.compared, hash.reveal());
    assert_eq!(order.now, at(60));
    let stored = s.base.store.entries();
    assert_eq!(stored.len(), entries + 1);
    assert!(stored.iter().any(|entry| entry.id == order.entry_id));

    // The token still works for a while, but its user is gone.
    let again = s.delete(1, s.asha, PASSWORD).await;
    assert_eq!(again, Err(DeletionError::Unauthenticated));
    assert_eq!(s.ports.take(), ["read"]);
}

#[tokio::test(start_paused = true)]
async fn only_a_missing_or_too_long_password_is_an_invalid_one() {
    let s = Setup::new().await;
    let long = "x".repeat(129);
    for (password, problem) in [
        (None, FieldProblem::Required),
        (Some(long.as_str()), FieldProblem::TooLong),
    ] {
        // More often than any limit allows.
        for _ in 0..6 {
            let error = s.deletion.delete(s.asha, password, from(1)).await;
            let field = RequestField::Password;
            let expected = vec![FieldError { field, problem }];
            assert_eq!(error, Err(DeletionError::Invalid(expected)));
        }
    }
    assert_eq!(s.ports.take(), NOTHING);
    // Too short, too common, and the user's own address: just wrong.
    for password in ["", "x", "passwordpassword", "Asha@Example.com"] {
        let error = s.delete(1, s.asha, password).await;
        assert_eq!(error, Err(DeletionError::WrongPassword));
        assert_eq!(s.ports.take(), REFUSED_BY_THE_PASSWORD);
    }
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
}

/// Six times each, which would be too many if it counted.
async fn assert_not_counted(
    s: &Setup,
    password: &str,
    expected: DeletionError,
    steps: &[&str],
    prepare: impl Fn(&Setup),
) {
    let before = s.stored(s.asha);
    for _ in 0..6 {
        prepare(s);
        let answer = s.delete(1, s.asha, password).await;
        assert_eq!(answer, Err(expected.clone()));
        assert_eq!(s.ports.take(), steps, "{expected:?}");
        assert_eq!(s.stored(s.asha), before, "{expected:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn whatever_fails_changes_nothing_is_not_repeated_and_does_not_count() {
    use DeletionError::{Failed, OutcomeUnknown, Unavailable};

    let s = Setup::new().await;
    let invalid = || {
        let error = EmailAddress::parse("no address").unwrap_err();
        RepositoryError::InvalidRecord(error)
    };
    assert_not_counted(&s, PASSWORD, Unavailable, &["read"], |s| {
        *s.ports.read_fails.lock().unwrap() = Some(RepositoryError::Unavailable);
    })
    .await;
    assert_not_counted(&s, PASSWORD, Failed, &["read"], |s| {
        *s.ports.read_fails.lock().unwrap() = Some(invalid());
    })
    .await;
    // Not compared, so a wrong password is no failure either.
    for (error, expected) in [
        (PasswordHasherError::Busy, Unavailable),
        (PasswordHasherError::Failed, Failed),
    ] {
        assert_not_counted(&s, WRONG, expected, &REFUSED_BY_THE_PASSWORD, |s| {
            *s.ports.hasher_fails.lock().unwrap() = Some(error);
        })
        .await;
    }
    for (error, expected) in [
        (UserDeletionError::Unavailable, Unavailable),
        (UserDeletionError::Inconsistent, Failed),
        (UserDeletionError::OutcomeUnknown, OutcomeUnknown),
    ] {
        assert_not_counted(&s, PASSWORD, expected, &COMPLETE, |s| {
            *s.ports.deletion_fails.lock().unwrap() = Some(error);
        })
        .await;
    }
    // The same from the store itself.
    assert_not_counted(&s, PASSWORD, Unavailable, &COMPLETE, |s| {
        s.base.store.fail_next_begin();
    })
    .await;
    assert_not_counted(&s, PASSWORD, OutcomeUnknown, &COMPLETE, |s| {
        s.base
            .store
            .lose_next_commit(CommitFault::LostBeforeStoring);
    })
    .await;
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_user_without_an_account_is_a_defect() {
    let s = Setup::new().await;
    let store = &s.base.store;
    // Nobody else has this ID, and a registration would also have opened an account.
    let samples = crate::test_support::samples::Samples::default();
    let user = NewUser {
        id: UserId::from_uuid(uuid::Uuid::from_u128(1)),
        ..samples.new_user("nobody@example.com")
    };
    let hash = store.password_hash(s.asha.user_id).unwrap();
    let mut tx = RegistrationUnitOfWorkFactory::begin(store).await.unwrap();
    tx.new_user().insert_user(&user).await.unwrap();
    tx.commit().await.unwrap();
    store.set_password_hash(user.id, hash.reveal());
    let caller = Caller {
        user_id: user.id,
        session_id: s.asha.session_id,
    };
    let answer = s.delete(1, caller, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Failed));
    assert_eq!(s.ports.take(), COMPLETE);
    assert!(s.exists(caller));
}

/// The first try may have worked. Only the user may ask again.
#[tokio::test(start_paused = true)]
async fn after_an_unknown_outcome_nothing_is_tried_again() {
    let s = Setup::new().await;
    s.base.store.lose_next_commit(CommitFault::LostAfterStoring);
    let answer = s.delete(1, s.asha, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::OutcomeUnknown));
    settle().await;
    assert_eq!(s.ports.take(), COMPLETE);
    assert!(!s.exists(s.asha));
}

#[tokio::test(start_paused = true)]
async fn whatever_changes_during_the_comparison_is_noticed() {
    use DeletionError::{Unauthenticated, WrongPassword};

    for (change, expected) in [
        ("password", WrongPassword),
        ("logout", Unauthenticated),
        ("expiry", Unauthenticated),
        ("user", Unauthenticated),
        ("other session", Unauthenticated),
    ] {
        let s = Setup::new().await;
        let (store, clock) = (s.base.store.clone(), s.base.clock.clone());
        let asha = s.asha;
        let mut caller = asha;
        match change {
            "password" => s.meanwhile(async move {
                store.set_password_hash(asha.user_id, "another-hash");
            }),
            "logout" => s.meanwhile(async move {
                let record = SessionRecord {
                    id: AuditEntryId::from_uuid(uuid::Uuid::from_u128(1)),
                    request_id: "req_test".to_owned(),
                    created_at: clock.now(),
                };
                let own = SessionToEnd::Own(asha.session_id);
                store.end(asha.user_id, own, &record).await.unwrap();
            }),
            "expiry" => s.meanwhile(async move { clock.set(at(0) + SESSION_LIFETIME) }),
            "user" => s.meanwhile(async move { store.remove_user(asha.user_id) }),
            // Of somebody else.
            _ => caller.session_id = s.ravi.session_id,
        }
        let answer = s.delete(1, caller, PASSWORD).await;
        assert_eq!(answer, Err(expected), "{change}");
        assert_eq!(s.ports.take(), COMPLETE, "{change}");
        assert_eq!(s.exists(asha), change != "user", "{change}");
        let accounts = s.base.store.accounts_of(asha.user_id);
        assert_eq!(accounts.len(), 1, "{change}");
    }
}

/// The password was right when it was compared.
#[tokio::test(start_paused = true)]
async fn a_right_password_never_counts_even_if_nothing_is_deleted() {
    let s = Setup::new().await;
    let id = s.asha.user_id;
    let hash = s.base.store.password_hash(id).unwrap();
    for _ in 0..6 {
        let store = s.base.store.clone();
        s.meanwhile(async move { store.set_password_hash(id, "another-hash") });
        let answer = s.delete(1, s.asha, PASSWORD).await;
        assert_eq!(answer, Err(DeletionError::WrongPassword));
        s.base.store.set_password_hash(id, hash.reveal());
    }
    let ended = Caller {
        session_id: s.ravi.session_id,
        ..s.asha
    };
    for _ in 0..6 {
        let answer = s.delete(1, ended, PASSWORD).await;
        assert_eq!(answer, Err(DeletionError::Unauthenticated));
    }
    assert_eq!(s.sign_in(1, ASHA, PASSWORD).await, Ok(()));
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
}

/// Registered as `Asha@Example.com`, and the login uses other cases.
#[tokio::test(start_paused = true)]
async fn login_and_deletion_count_together_in_any_order() {
    for kinds in [
        [Delete; 5],
        [Login; 5],
        [Delete, Delete, Delete, Login, Login],
        [Login, Delete, Login, Delete, Login],
    ] {
        for last in [Login, Delete] {
            let s = Setup::new().await;
            for kind in kinds {
                s.guess(kind, 1).await;
            }
            s.ports.take();
            let refused = s.attempt(last, 1, PASSWORD).await;
            assert_eq!(refused, Seen::TooMany, "{kinds:?} {last:?}");
            assert!(!s.ports.take().contains(&"compare"));
            assert!(s.exists(s.asha));
            // Another spelling does not help, but another network does.
            let answer = s.sign_in(1, "asha@example.COM", PASSWORD).await;
            assert!(matches!(answer, Err(LoginError::TooMany(_))));
            assert_eq!(s.attempt(last, 2, PASSWORD).await, Seen::Right);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_says_when_to_try_again() {
    let s = Setup::new().await;
    for _ in 0..5 {
        s.guess(Delete, 1).await;
    }
    let Err(DeletionError::TooMany(TooMany { retry_after })) = s.delete(1, s.asha, PASSWORD).await
    else {
        panic!("it is not refused");
    };
    s.time.advance(retry_after);
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn one_network_has_one_allowance_for_all_users_and_both_kinds() {
    let s = Setup::new().await;
    let others = [
        "a@example.com",
        "b@example.com",
        "c@example.com",
        "d@example.com",
    ];
    for number in 0..5 {
        assert_eq!(
            s.delete(1, s.asha, WRONG).await,
            Err(DeletionError::WrongPassword)
        );
        let ravi = if number % 2 == 0 {
            s.delete(1, s.ravi, WRONG).await == Err(DeletionError::WrongPassword)
        } else {
            s.sign_in(1, RAVI, WRONG).await == Err(LoginError::WrongCredentials)
        };
        assert!(ravi);
        for email in others {
            let error = s.sign_in(1, email, WRONG).await;
            assert_eq!(error, Err(LoginError::WrongCredentials));
        }
    }
    // Nobody has failed with this address yet, so only the network can be the reason.
    let new = s.base.register("new@example.com").await.unwrap().tokens;
    let new = s.base.tokens.verify(new.access_token.reveal()).unwrap();
    let new = Caller {
        user_id: new.user_id,
        session_id: new.session_id,
    };
    let refused = s.delete(1, new, PASSWORD).await;
    assert!(matches!(refused, Err(DeletionError::TooMany(_))));
    let refused = s.sign_in(1, "new@example.com", PASSWORD).await;
    assert!(matches!(refused, Err(LoginError::TooMany(_))));
    assert_eq!(s.delete(2, new, PASSWORD).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn failures_of_both_kinds_delay_both_before_the_comparison() {
    let s = Setup::new().await;
    for (networks, delay) in [(0..10, 1), (10..20, 2), (20..40, 4)] {
        for client in networks {
            let kind = if client % 2 == 0 { Login } else { Delete };
            s.guess(kind, client).await;
        }
        // Neither may forget the failures of the other.
        s.ports.take();
        s.sign_in(200, ASHA, PASSWORD).await.unwrap();
        assert_eq!(s.ports.take(), ["wait", "compare"]);
        *s.ports.deletion_fails.lock().unwrap() = Some(UserDeletionError::Unavailable);
        let answer = s.delete(200, s.asha, PASSWORD).await;
        assert_eq!(answer, Err(DeletionError::Unavailable));
        assert_eq!(s.ports.take(), ["read", "wait", "compare", "delete"]);
        let waits = s.ports.pause.waits();
        let expected = [Duration::from_secs(delay); 2];
        assert_eq!(waits[waits.len() - 2..], expected);
    }
}

#[tokio::test(start_paused = true)]
async fn of_twenty_guesses_at_once_five_are_compared() {
    let s = Setup::new().await;
    let mut guesses = JoinSet::new();
    for number in 0..20 {
        let kind = if number % 2 == 0 { Login } else { Delete };
        let (login, deletion) = (s.login.clone(), s.deletion.clone());
        guesses.spawn(attempt(login, deletion, s.asha, kind, 1, WRONG));
    }
    let seen = guesses.join_all().await;
    let count = |wanted| seen.iter().filter(|seen| **seen == wanted).count();
    assert_eq!((count(Seen::Wrong), count(Seen::TooMany)), (5, 15));
    let events = s.ports.take();
    let compared = events.iter().filter(|event| **event == "compare");
    assert_eq!(compared.count(), 5);
}

#[tokio::test(start_paused = true)]
async fn login_and_deletion_share_the_places_for_waiting() {
    let s = Setup::with(RecordingPause::closed()).await;
    // None of these is delayed yet.
    for client in 0..10 {
        s.guess(Login, client).await;
    }
    let kinds = [Login, Delete];
    let waiting: Vec<_> = (0..LOGINS_WAITING)
        .map(|i| s.spawn(kinds[i % 2], 100 + u8::try_from(i).unwrap()))
        .collect();
    settle().await;
    let waits = |s: &Setup| s.ports.take().iter().filter(|e| **e == "wait").count();
    assert_eq!(waits(&s), LOGINS_WAITING);
    for kind in kinds {
        let next = s.spawn(kind, 99);
        settle().await;
        assert_eq!(waits(&s), 0, "{kind:?}");
        assert_eq!(next.await.unwrap(), Seen::Wrong);
    }
    // The place of a cancelled deletion is free for a login, and the other way round.
    for (cancelled, next) in [(1, Login), (2, Delete)] {
        waiting[cancelled].abort();
        settle().await;
        let next = s.spawn(next, 98);
        settle().await;
        assert_eq!(waits(&s), 1);
        assert!(!next.is_finished());
    }
    s.ports.pause.end_all();
}

#[tokio::test(start_paused = true)]
async fn a_right_password_forgives_only_itself_and_a_cancelled_attempt_counts() {
    let s = Setup::new().await;
    for kind in [Delete, Login, Delete, Login] {
        s.guess(kind, 1).await;
    }
    *s.ports.deletion_fails.lock().unwrap() = Some(UserDeletionError::Unavailable);
    let answer = s.delete(1, s.asha, PASSWORD).await;
    assert_eq!(answer, Err(DeletionError::Unavailable));
    s.guess(Delete, 1).await;
    assert_eq!(s.attempt(Delete, 1, PASSWORD).await, Seen::TooMany);

    let s = Setup::with(RecordingPause::closed()).await;
    for client in 0..10 {
        s.guess(Delete, client).await;
    }
    for _ in 0..5 {
        let deletion = s.spawn(Delete, 200);
        settle().await;
        deletion.abort();
        assert!(deletion.await.unwrap_err().is_cancelled());
    }
    assert_eq!(s.attempt(Delete, 200, PASSWORD).await, Seen::TooMany);
    assert_eq!(s.attempt(Login, 200, PASSWORD).await, Seen::TooMany);
    assert!(s.exists(s.asha));
}

/// Whichever is first, no session is left.
#[tokio::test(start_paused = true)]
async fn a_login_at_the_same_time_leaves_no_session() {
    // The deletion is complete while the login still compares.
    let s = Setup::new().await;
    let (deletion, asha) = (s.deletion.clone(), s.asha);
    s.meanwhile(async move {
        let deleted = deletion.delete(asha, Some(PASSWORD), from(2)).await;
        assert_eq!(deleted, Ok(()));
    });
    let answer = s.sign_in(1, ASHA, PASSWORD).await;
    assert_eq!(answer, Err(LoginError::WrongCredentials));
    let own = |s: &Setup| {
        let sessions = s.base.store.sessions().into_iter();
        sessions
            .filter(|session| session.user_id == asha.user_id)
            .count()
    };
    assert_eq!((s.exists(s.asha), own(&s)), (false, 0));

    // The login is complete while the deletion still compares.
    let s = Setup::new().await;
    let login = s.login.clone();
    s.meanwhile(async move {
        let signed_in = login.login(credentials(ASHA, PASSWORD), from(2)).await;
        assert!(signed_in.is_ok());
    });
    assert_eq!(s.delete(1, s.asha, PASSWORD).await, Ok(()));
    assert_eq!((s.exists(s.asha), own(&s)), (false, 0));
}

/// Two requests of one user: the second one finds nobody.
#[tokio::test(start_paused = true)]
async fn of_two_deletions_at_once_one_succeeds() {
    let s = Setup::new().await;
    let (first, second) =
        tokio::join!(s.delete(1, s.asha, PASSWORD), s.delete(1, s.asha, PASSWORD));
    let mut answers = [first, second];
    answers.sort_by_key(Result::is_err);
    assert_eq!(answers, [Ok(()), Err(DeletionError::Unauthenticated)]);
}

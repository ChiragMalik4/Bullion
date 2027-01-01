mod codes;
mod deletion;
mod login;
mod recorder;
mod reset;
mod sessions;
mod verification;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use domain::policy::{ACCESS_TOKEN_LIFETIME, BACKGROUND_PLACES, SESSION_LIFETIME};
use domain::{
    CodePurpose, CodeSubject, EmailCode, FIRST_WATCHLIST_NAME, INITIAL_CAPITAL, LedgerEntryKind,
    NOTICE_VERSION, Password, PasswordHash, PortfolioStatus, RefreshToken, RefreshTokenHash,
    UserId,
};

use super::*;
use crate::ports::{
    AccessTokens, Background as _, CodeHasher as _, EmailSender, PasswordCheck, PasswordHasher,
    PasswordHasherError, RegistrationUnitOfWork, RegistrationUnitOfWorkFactory, SecretError,
    SecretGenerator, UnitOfWorkError,
};
use crate::test_support::fakes::{
    CommitFault, FakeAccessTokens, FakeAccountProvider, FakeBackground, FakeCodeHasher,
    FakeExecutionProvider, FakeHistoricalProvider, FakeInstrumentProvider, FakeLiveProvider,
    FakePasswordHasher, FixedClock, InMemoryStore, ManualClock, Mode, Point, RecordingEmails,
    SequentialIds, SequentialSecrets, SteeredBackground,
};
use crate::test_support::samples::{at, catalogue};
use crate::{
    ApprovedProviders, ClientNetwork, MarketDataMode, Providers, RateLimiter, UnavailableReason,
};

const PASSWORD: &str = "a long enough secret";
/// The user, four records of theirs, the account, its portfolio and the credit.
const STEPS: usize = 8;

/// Counts the transactions, which a registration must never repeat.
struct Counted {
    store: InMemoryStore,
    begun: AtomicUsize,
}

#[async_trait]
impl RegistrationUnitOfWorkFactory for Counted {
    async fn begin(&self) -> Result<Box<dyn RegistrationUnitOfWork>, UnitOfWorkError> {
        self.begun.fetch_add(1, Ordering::Relaxed);
        RegistrationUnitOfWorkFactory::begin(&self.store).await
    }
}

struct Fixture {
    store: InMemoryStore,
    transactions: Arc<Counted>,
    accounts: Arc<FakeAccountProvider>,
    clock: Arc<FixedClock>,
    tokens: Arc<FakeAccessTokens>,
    passwords: Arc<dyn PasswordHasher>,
    secrets: Arc<dyn SecretGenerator>,
    ids: Arc<SequentialIds>,
    emails: Arc<RecordingEmails>,
    background: FakeBackground,
    steered: SteeredBackground,
    codes: CodePorts,
    registration: RegistrationService,
}

impl Fixture {
    fn new() -> Self {
        let passwords = Arc::new(FakePasswordHasher::default());
        Self::with(passwords, Arc::new(SequentialSecrets::default()))
    }

    fn without_sender() -> Self {
        let passwords = Arc::new(FakePasswordHasher::default());
        Self::build(passwords, Arc::new(SequentialSecrets::default()), false)
    }

    fn with(passwords: Arc<dyn PasswordHasher>, secrets: Arc<dyn SecretGenerator>) -> Self {
        Self::build(passwords, secrets, true)
    }

    fn build(
        passwords: Arc<dyn PasswordHasher>,
        secrets: Arc<dyn SecretGenerator>,
        has_sender: bool,
    ) -> Self {
        let store = InMemoryStore::new(Duration::from_secs(2));
        let ids = Arc::new(SequentialIds::new(1));
        let clock = Arc::new(FixedClock::new(at(0)));
        let accounts = FakeAccountProvider::new(
            Arc::new(store.clone()),
            Arc::new(SequentialIds::new(2)),
            clock.clone(),
        );
        let accounts = Arc::new(accounts);
        let providers = Providers {
            instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
            historical: Some(Arc::new(FakeHistoricalProvider::new(vec![]))),
            live: Some(Arc::new(FakeLiveProvider::new([]))),
            execution: Arc::new(FakeExecutionProvider::default()),
            account: accounts.clone(),
        };
        let approved = ApprovedProviders::approve(providers, MarketDataMode::Simulated, None);
        let transactions = Arc::new(Counted {
            store: store.clone(),
            begun: AtomicUsize::new(0),
        });
        let tokens = Arc::new(FakeAccessTokens::new(clock.clone()));
        let emails = Arc::new(RecordingEmails::default());
        let background = FakeBackground::default();
        let steered = SteeredBackground::new(Arc::new(background.clone()));
        let codes = CodePorts {
            hasher: Arc::new(FakeCodeHasher),
            secrets: secrets.clone(),
            ids: ids.clone(),
            sender: has_sender.then(|| emails.clone() as Arc<dyn EmailSender>),
            background: Arc::new(steered.clone()),
        };
        let ports = RegistrationPorts {
            transactions: transactions.clone(),
            passwords: passwords.clone(),
            tokens: tokens.clone(),
            secrets: secrets.clone(),
            ids: ids.clone(),
            clock: clock.clone(),
            codes: codes.clone(),
        };
        Self {
            registration: RegistrationService::new(&approved.ok().unwrap(), ports),
            store,
            transactions,
            accounts,
            clock,
            tokens,
            passwords,
            secrets,
            ids,
            emails,
            background,
            steered,
            codes,
        }
    }

    async fn register(&self, email: &str) -> Result<Registered, RegistrationError> {
        self.registration.register(request(email), "req_test").await
    }

    fn begun(&self) -> usize {
        self.transactions.begun.load(Ordering::Relaxed)
    }
}

fn request(email: &str) -> RegistrationRequest {
    RegistrationRequest {
        email: Some(email.to_owned()),
        password: Some(PASSWORD.to_owned()),
        display_name: Some("Asha".to_owned()),
        adult_declaration: Some(true),
        notice_version: Some(NOTICE_VERSION.to_owned()),
        device_label: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_registration_creates_everything_a_user_needs() {
    let f = Fixture::new();
    let Registered { user, tokens } = f.register("Asha@Example.com").await.unwrap();
    assert_eq!(user.email.original(), "Asha@Example.com");
    assert_eq!(user.name.as_ref().unwrap().as_str(), "Asha");
    assert!(!user.is_email_verified);
    assert_eq!(user.created_at, at(0));
    assert_eq!(tokens.access_expires_at, at(0) + ACCESS_TOKEN_LIFETIME);
    assert_eq!(tokens.refresh_expires_at, at(0) + SESSION_LIFETIME);

    let [stored] = &f.store.registered()[..] else {
        panic!("not exactly one user");
    };
    assert_eq!(stored.user.id, user.id);
    assert_eq!(stored.user.notice_version, NOTICE_VERSION);
    for time in [
        stored.user.adult_declared_at,
        stored.user.notice_accepted_at,
        stored.user.created_at,
    ] {
        assert_eq!(time, at(0));
    }
    let [list] = stored.watchlists[..] else {
        panic!("not exactly one watchlist");
    };
    assert_eq!(list.name, FIRST_WATCHLIST_NAME);
    let [session] = &stored.sessions[..] else {
        panic!("not exactly one session");
    };
    assert_eq!(session.expires_at, tokens.refresh_expires_at);
    // Only the hash of the token is stored, made by the generator that made the token.
    let hash = SequentialSecrets::default().refresh_token_hash(&tokens.refresh_token);
    assert_eq!(session.refresh_token_hash, hash);
    let [record] = &stored.records[..] else {
        panic!("not exactly one audit entry");
    };
    assert_eq!(record.request_id, "req_test");

    let claims = f.tokens.verify(tokens.access_token.reveal()).unwrap();
    assert_eq!((claims.user_id, claims.session_id), (user.id, session.id));

    let accounts = f.store.accounts_of(user.id);
    let [(_, portfolios, ledger)] = &accounts[..] else {
        panic!("not exactly one account");
    };
    let ([portfolio], [credit]) = (&portfolios[..], &ledger[..]) else {
        panic!("not exactly one portfolio with one entry");
    };
    assert_eq!(portfolio.data().status, PortfolioStatus::Active);
    assert_eq!(portfolio.data().balances.cash, INITIAL_CAPITAL);
    assert_eq!(credit.data().kind, LedgerEntryKind::InitialCredit);
    assert_eq!(credit.data().amount, INITIAL_CAPITAL);
    assert_eq!(INITIAL_CAPITAL.paise(), 100_000_000);
}

/// Until every task in the background that can go on has ended.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

fn problems(errors: &RegistrationError) -> Vec<(RequestField, FieldProblem)> {
    let RegistrationError::Invalid(errors) = errors else {
        panic!("{errors:?}");
    };
    errors.iter().map(|e| (e.field, e.problem)).collect()
}

#[tokio::test]
async fn every_wrong_field_is_reported_at_once_and_nothing_is_done() {
    use FieldProblem::*;
    use RequestField::*;

    let f = Fixture::new();
    let nothing = RegistrationRequest::default();
    let wrong = RegistrationRequest {
        email: Some("asha".to_owned()),
        password: Some("short".to_owned()),
        display_name: Some(" ".to_owned()),
        adult_declaration: Some(false),
        notice_version: Some("draft-0".to_owned()),
        device_label: Some(String::new()),
    };
    for (request, expected) in [
        (
            nothing,
            vec![
                (Email, Required),
                (Password, Required),
                (AdultDeclaration, Required),
                (NoticeVersion, Required),
            ],
        ),
        (
            wrong,
            vec![
                (Email, Invalid),
                (Password, TooShort),
                (DisplayName, Invalid),
                (AdultDeclaration, MustBeTrue),
                (NoticeVersion, NotCurrent),
                (DeviceLabel, Invalid),
            ],
        ),
    ] {
        let error = f.registration.register(request, "req_test").await;
        assert_eq!(problems(&error.unwrap_err()), expected);
    }
    for (password, problem) in [
        ("x".repeat(129), TooLong),
        ("passwordpassword".to_owned(), TooCommon),
        // The address of the user.
        ("Asha.Rao@Example.com".to_owned(), TooCommon),
    ] {
        let mut request = request("asha.rao@example.com");
        request.password = Some(password);
        let error = f.registration.register(request, "req_test").await;
        let found = problems(&error.unwrap_err());
        assert_eq!(found, [(RequestField::Password, problem)]);
    }
    assert_eq!(f.begun(), 0);
}

/// Must never be asked.
struct NoHasher;

#[async_trait]
impl PasswordHasher for NoHasher {
    async fn hash(&self, _: Password) -> Result<PasswordHash, PasswordHasherError> {
        panic!("a password was hashed")
    }

    async fn verify(
        &self,
        _: Password,
        _: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        panic!("a password was compared")
    }
}

/// Exactly the current draft, before anything is hashed or the database is asked. So the answer
/// is the same for an address that is registered already (M6-14).
#[tokio::test(start_paused = true)]
async fn only_the_current_notice_is_accepted() {
    use FieldProblem::{NotCurrent, Required};

    assert_eq!(NOTICE_VERSION, "draft-4");
    let f = Fixture::with(Arc::new(NoHasher), Arc::new(SequentialSecrets::default()));
    for (version, problem) in [
        (Some("draft-3"), NotCurrent),
        (Some("draft-2"), NotCurrent),
        (Some("Draft-4"), NotCurrent),
        (Some("draft-4 "), NotCurrent),
        (Some("draft-5"), NotCurrent),
        (Some(""), NotCurrent),
        (None, Required),
    ] {
        let mut request = request("asha@example.com");
        request.notice_version = version.map(str::to_owned);
        let error = f.registration.register(request, "req_test").await;
        let found = problems(&error.unwrap_err());
        assert_eq!(
            found,
            [(RequestField::NoticeVersion, problem)],
            "{version:?}"
        );
    }
    assert_eq!(f.begun(), 0);
}

#[tokio::test(start_paused = true)]
async fn name_and_device_label_are_optional() {
    let f = Fixture::new();
    let mut without = request("asha@example.com");
    without.display_name = None;
    let registered = f.registration.register(without, "req_test").await;
    assert_eq!(registered.unwrap().user.name, None);
    let mut with = request("ravi@example.com");
    with.device_label = Some("Pixel 9".to_owned());
    f.registration.register(with, "req_test").await.unwrap();
    let stored = f.store.registered();
    let labels = stored.iter().map(|user| {
        let label = user.sessions[0].device_label.as_ref();
        label.map(|label| label.as_str().to_owned())
    });
    let labels: Vec<_> = labels.collect();
    assert_eq!(labels, [None, Some("Pixel 9".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn an_address_is_registered_once() {
    let f = Fixture::new();
    f.register("asha@example.com").await.unwrap();
    let again = f.register("ASHA@example.com").await;
    assert_eq!(again.unwrap_err(), RegistrationError::EmailTaken);
    assert_eq!(f.store.registered().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn of_many_at_once_one_is_registered() {
    let f = Fixture::new();
    let attempts = (0..20).map(|i| {
        let email = if i % 2 == 0 {
            "asha@example.com"
        } else {
            "Asha@Example.COM"
        };
        f.register(email)
    });
    let results = futures_util::future::join_all(attempts).await;
    let (registered, refused): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!(registered.len(), 1);
    for error in refused {
        assert_eq!(error.unwrap_err(), RegistrationError::EmailTaken);
    }
    assert_eq!(f.store.registered().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failure_at_any_step_stores_nothing_and_is_not_repeated() {
    for failing in 0..STEPS {
        let f = Fixture::new();
        f.store.fail_operation_after(failing);
        let error = f.register("asha@example.com").await.unwrap_err();
        assert_eq!(error, RegistrationError::Unavailable, "step {failing}");
        assert!(f.store.registered().is_empty(), "step {failing}");
        assert_eq!(f.begun(), 1);
        // Neither a lock nor the address is left behind.
        f.register("asha@example.com").await.unwrap();
    }
    // There is no further step.
    let f = Fixture::new();
    f.store.fail_operation_after(STEPS);
    f.register("asha@example.com").await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_first_code_is_stored_with_the_user_and_then_sent() {
    let f = Fixture::new();
    let user = f.register("Asha@Example.com").await.unwrap().user;
    let stored = f.store.codes(user.id).unwrap();
    let [code] = &stored.codes[..] else {
        panic!("not exactly one code");
    };
    assert_eq!(code.purpose, CodePurpose::VerifyEmail);
    assert_eq!((code.created_at, code.ended_at), (at(0), None));
    settle().await;
    let [email] = &f.emails.sent()[..] else {
        panic!("not exactly one email");
    };
    assert_eq!(email.to.original(), "Asha@Example.com");
    assert_eq!(email.purpose, CodePurpose::VerifyEmail);
    let subject = CodeSubject {
        user_id: user.id,
        purpose: CodePurpose::VerifyEmail,
    };
    let hash = FakeCodeHasher.hash(subject, &email.code);
    assert_eq!(code.hash, *hash.as_bytes());
    assert_eq!(f.background.free(), BACKGROUND_PLACES);
}

/// The user can ask for a code later.
#[tokio::test(start_paused = true)]
async fn without_a_sender_or_a_free_place_there_is_no_code() {
    for has_sender in [false, true] {
        let f = if has_sender {
            Fixture::new()
        } else {
            Fixture::without_sender()
        };
        let mut taken = Vec::new();
        if has_sender {
            taken.extend((0..BACKGROUND_PLACES).map(|_| f.background.reserve("req_1").unwrap()));
        }
        let user = f.register("asha@example.com").await.unwrap().user;
        assert!(f.store.codes(user.id).unwrap().codes.is_empty());
        settle().await;
        assert!(f.emails.sent().is_empty());
    }
}

/// Before the commit and after one that is not certain.
#[tokio::test(start_paused = true)]
async fn no_code_is_sent_unless_the_user_is_stored_for_certain() {
    let f = Fixture::new();
    for failing in 0..STEPS {
        f.store.fail_operation_after(failing);
        f.register("asha@example.com").await.unwrap_err();
        assert_eq!(f.background.free(), BACKGROUND_PLACES);
    }
    for fault in [
        CommitFault::LostBeforeStoring,
        CommitFault::LostAfterStoring,
    ] {
        f.store.lose_next_commit(fault);
        f.register("asha@example.com").await.unwrap_err();
    }
    f.register("asha@example.com").await.unwrap_err();
    settle().await;
    assert!(f.emails.sent().is_empty());
    assert_eq!(f.background.free(), BACKGROUND_PLACES);
}

/// Cases 6a to 6f and 7 of ADR-0010. A panic of the request reaches whoever calls the service,
/// and the API turns it into a `500`.
#[tokio::test(start_paused = true)]
async fn a_panic_at_any_point_leaves_a_registration_whole() {
    let unknown = Some(RegistrationError::OutcomeUnknown);
    for (point, answer, is_stored, emails) in [
        (Point::BeforeHandover, None, false, 0),
        (Point::BeforeCommit, Some(unknown.clone()), false, 0),
        (Point::DuringCommit, Some(unknown.clone()), true, 0),
        (Point::AfterCommit, Some(unknown), true, 0),
        (Point::BeforeSending, Some(None), true, 0),
        (Point::Sending, Some(None), true, 1),
        (Point::AfterHandover, None, true, 1),
    ] {
        let f = Arc::new(Fixture::new());
        f.steered.panic_at(point);
        let request = f.clone();
        let request = tokio::spawn(async move { request.register("asha@example.com").await });
        let result = request.await.ok().map(Result::err);
        assert_eq!(result, answer, "{point:?}");
        settle().await;
        let stored = f.store.registered();
        assert_eq!(stored.len(), usize::from(is_stored), "{point:?}");
        for user in stored {
            assert_eq!(f.store.codes(user.user.id).unwrap().codes.len(), 1);
        }
        assert_eq!(f.emails.sent().len(), emails, "{point:?}");
        assert_eq!(f.background.free(), BACKGROUND_PLACES, "{point:?}");
        assert_eq!(f.begun(), 1);
    }
}

/// The request ends before the handover, during the commit, and after it.
#[tokio::test(start_paused = true)]
async fn a_client_that_leaves_loses_no_code() {
    let f = Arc::new(Fixture::new());
    let start = |email: &'static str| {
        let f = f.clone();
        tokio::spawn(async move { f.register(email).await })
    };
    // The second waits for the first, inside its transaction.
    f.steered.hold_at(Point::BeforeCommit);
    let first = start("first@example.com");
    settle().await;
    let second = start("second@example.com");
    settle().await;
    assert_eq!(f.background.free(), BACKGROUND_PLACES - 2);
    second.abort();
    settle().await;
    assert_eq!(f.background.free(), BACKGROUND_PLACES - 1);

    first.abort();
    settle().await;
    assert!(f.store.registered().is_empty() && f.emails.sent().is_empty());
    f.steered.release(Point::BeforeCommit);
    settle().await;
    assert_eq!(f.store.registered().len(), 1);
    assert_eq!(f.emails.take().len(), 1);

    f.steered.hold_at(Point::AfterCommit);
    let third = start("third@example.com");
    settle().await;
    assert_eq!(f.store.registered().len(), 2);
    third.abort();
    settle().await;
    assert!(f.emails.sent().is_empty());
    f.steered.release(Point::AfterCommit);
    settle().await;
    let [email] = &f.emails.take()[..] else {
        panic!("not exactly one email");
    };
    assert_eq!(email.to.original(), "third@example.com");
    assert_eq!(f.background.free(), BACKGROUND_PLACES);
}

#[tokio::test(start_paused = true)]
async fn an_account_provider_that_does_not_work_stops_the_registration() {
    let f = Fixture::new();
    f.accounts
        .set_mode(Mode::Unavailable(UnavailableReason::DependencyUnavailable));
    let error = f.register("asha@example.com").await.unwrap_err();
    assert_eq!(error, RegistrationError::Unavailable);
    f.accounts
        .set_mode(Mode::Unavailable(UnavailableReason::NotSupported));
    let error = f.register("asha@example.com").await.unwrap_err();
    assert_eq!(error, RegistrationError::Failed);
    assert!(f.store.registered().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_unknown_outcome_is_reported_and_never_repeated() {
    for (fault, is_stored) in [
        (CommitFault::LostAfterStoring, true),
        (CommitFault::LostBeforeStoring, false),
    ] {
        let f = Fixture::new();
        f.store.lose_next_commit(fault);
        let error = f.register("asha@example.com").await.unwrap_err();
        assert_eq!(error, RegistrationError::OutcomeUnknown);
        assert_eq!(f.begun(), 1);
        assert_eq!(f.store.registered().len(), usize::from(is_stored));

        // Only a new request of the user shows what happened.
        let again = f.register("asha@example.com").await;
        if is_stored {
            assert_eq!(again.unwrap_err(), RegistrationError::EmailTaken);
        } else {
            again.unwrap();
        }
        assert_eq!(f.store.registered().len(), 1);
    }
}

#[tokio::test]
async fn without_a_transaction_nobody_is_registered() {
    let f = Fixture::new();
    f.store.fail_next_begin();
    let error = f.register("asha@example.com").await.unwrap_err();
    assert_eq!(error, RegistrationError::Unavailable);
    assert_eq!(f.begun(), 1);
}

struct NoHashes(PasswordHasherError);

#[async_trait]
impl PasswordHasher for NoHashes {
    async fn hash(&self, _: Password) -> Result<PasswordHash, PasswordHasherError> {
        Err(self.0)
    }

    async fn verify(
        &self,
        _: Password,
        _: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        Err(self.0)
    }
}

struct NoSecrets;

impl SecretGenerator for NoSecrets {
    fn refresh_token(&self) -> Result<RefreshToken, SecretError> {
        Err(SecretError)
    }

    fn refresh_token_hash(&self, _: &RefreshToken) -> RefreshTokenHash {
        unreachable!("there is no token")
    }

    fn email_code(&self) -> Result<EmailCode, SecretError> {
        Err(SecretError)
    }
}

/// Above all, no connection is in use while a password waits to be hashed.
#[tokio::test]
async fn what_fails_before_the_transaction_never_starts_it() {
    let secrets = || Arc::new(SequentialSecrets::default());
    let busy = Fixture::with(Arc::new(NoHashes(PasswordHasherError::Busy)), secrets());
    let broken = Fixture::with(Arc::new(NoHashes(PasswordHasherError::Failed)), secrets());
    let without_secrets =
        Fixture::with(Arc::new(FakePasswordHasher::default()), Arc::new(NoSecrets));
    for (f, expected) in [
        (busy, RegistrationError::Unavailable),
        (broken, RegistrationError::Failed),
        (without_secrets, RegistrationError::Failed),
    ] {
        let error = f.register("asha@example.com").await.unwrap_err();
        assert_eq!(error, expected);
        assert_eq!(f.begun(), 0);
    }
}

fn authentication(f: &Fixture) -> (AuthenticationService, Arc<ManualClock>) {
    let time = Arc::new(ManualClock::default());
    let limiter = Arc::new(RateLimiter::new(time.clone()));
    (AuthenticationService::new(f.tokens.clone(), limiter), time)
}

#[tokio::test(start_paused = true)]
async fn a_token_shows_who_sends_a_request_until_it_expires() {
    let f = Fixture::new();
    let (service, _) = authentication(&f);
    let Registered { user, tokens } = f.register("asha@example.com").await.unwrap();
    let token = tokens.access_token.reveal();
    assert_eq!(service.authenticate(token).unwrap().user_id, user.id);
    for wrong in ["", "nonsense", tokens.refresh_token.reveal()] {
        assert_eq!(service.authenticate(wrong), Err(Unauthenticated::Invalid));
    }
    f.clock.set(tokens.access_expires_at);
    assert_eq!(service.authenticate(token), Err(Unauthenticated::Expired));
}

#[tokio::test(start_paused = true)]
async fn the_requests_of_a_user_and_of_a_client_are_limited() {
    let f = Fixture::new();
    let (service, time) = authentication(&f);
    let first = f.register("asha@example.com").await.unwrap().tokens;
    let other = f.register("ravi@example.com").await.unwrap().tokens;
    for _ in 0..300 {
        service.authenticate(first.access_token.reveal()).unwrap();
    }
    let refused = service.authenticate(first.access_token.reveal());
    assert!(matches!(refused, Err(Unauthenticated::TooMany(_))));
    assert!(service.authenticate(other.access_token.reveal()).is_ok());

    let client = ClientNetwork::of(IpAddr::V4(Ipv4Addr::LOCALHOST));
    for _ in 0..10 {
        service.admit(client).unwrap();
    }
    assert!(service.admit(client).is_err());
    time.advance(Duration::from_secs(60));
    assert!(service.admit(client).is_ok());
    assert!(service.authenticate(first.access_token.reveal()).is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_profile_belongs_to_its_user() {
    let f = Fixture::new();
    let service = ProfileService::new(Arc::new(f.store.clone()));
    let user = f.register("asha@example.com").await.unwrap().user;
    f.register("ravi@example.com").await.unwrap();
    assert_eq!(service.profile(user.id).await, Ok(user.clone()));
    let unknown = UserId::from_uuid(uuid::Uuid::nil());
    let error = service.profile(unknown).await.unwrap_err();
    assert_eq!(error, ProfileError::UnknownUser);
    f.store.fail_operation_after(0);
    let error = service.profile(user.id).await.unwrap_err();
    assert_eq!(error, ProfileError::Unavailable);
}

//! Most tests send real HTTP to a server on a free port. The server belongs to the runtime
//! of its test and ends with it, whether the test passes or fails.

mod auth;
mod body;
mod client;
mod codes;
mod deletion;
mod health;
mod log;
mod openapi;
mod problem;
mod request_id;
mod sessions;

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use application::test_support::fakes::{
    FakeAccessTokens, FakeAccountProvider, FakeBackground, FakeCodeHasher, FakeExecutionProvider,
    FakeHistoricalProvider, FakeInstrumentProvider, FakeLiveProvider, FakePasswordHasher,
    FixedClock, InMemoryStore, ManualClock, RecordingEmails, RecordingPause, SequentialIds,
    SequentialSecrets, SteeredBackground,
};
use application::test_support::samples::{at, catalogue};
use application::{
    ApprovedProviders, AuthenticationService, CodePorts, DeletionPorts, EmailVerificationService,
    LoginPorts, LoginService, MarketDataMode, PasswordResetService, ProfileService, Providers,
    RateLimiter, ReadinessService, RegistrationPorts, RegistrationService, RequestIdService,
    ResetPorts, SessionPorts, SessionService, UserDeletionService, VerificationPorts,
};
use axum::{Extension, Router};

use crate::{AppServices, AppState, PeerAddress};
use client::Server;

/// Services over working fakes. `execution` can be made unavailable, `store` can fail, and
/// the clocks move only when told: `clock` for tokens and records, `time` for the limits.
struct Fixture {
    execution: Arc<FakeExecutionProvider>,
    store: InMemoryStore,
    clock: Arc<FixedClock>,
    time: Arc<ManualClock>,
    tokens: Arc<FakeAccessTokens>,
    readiness: Arc<ReadinessService>,
    emails: Arc<RecordingEmails>,
    background: SteeredBackground,
    state: AppState,
}

impl Fixture {
    fn new() -> Self {
        Self::with_emails(true)
    }

    /// `false` for a server that cannot send emails.
    fn with_emails(can_send: bool) -> Self {
        // Its own IDs for every server, so that the shared log can tell requests apart.
        static SERIES: AtomicU16 = AtomicU16::new(2);
        let series = SERIES.fetch_add(1, Ordering::Relaxed);
        let execution = Arc::new(FakeExecutionProvider::default());
        let store = InMemoryStore::new(Duration::from_secs(1));
        let clock = Arc::new(FixedClock::new(at(0)));
        let account = FakeAccountProvider::new(
            Arc::new(store.clone()),
            Arc::new(SequentialIds::new(1)),
            clock.clone(),
        );
        let providers = Providers {
            instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
            historical: Some(Arc::new(FakeHistoricalProvider::new(vec![]))),
            live: Some(Arc::new(FakeLiveProvider::new([]))),
            execution: execution.clone(),
            account: Arc::new(account),
        };
        let approved = ApprovedProviders::approve(providers, MarketDataMode::Simulated, None);
        let approved = approved.ok().unwrap();
        let tokens = Arc::new(FakeAccessTokens::new(clock.clone()));
        let passwords = Arc::new(FakePasswordHasher::default());
        let secrets = Arc::new(SequentialSecrets::default());
        let ids = Arc::new(SequentialIds::new(0));
        let emails = Arc::new(RecordingEmails::default());
        let background = SteeredBackground::new(Arc::new(FakeBackground::default()));
        let codes = CodePorts {
            hasher: Arc::new(FakeCodeHasher),
            secrets: secrets.clone(),
            ids: ids.clone(),
            sender: can_send.then(|| emails.clone() as _),
            background: Arc::new(background.clone()),
        };
        let ports = RegistrationPorts {
            transactions: Arc::new(store.clone()),
            passwords: passwords.clone(),
            tokens: tokens.clone(),
            secrets: secrets.clone(),
            ids: ids.clone(),
            clock: clock.clone(),
            codes: codes.clone(),
        };
        let verification = VerificationPorts {
            store: Arc::new(store.clone()),
            codes: codes.clone(),
            clock: clock.clone(),
        };
        let resets = ResetPorts {
            store: Arc::new(store.clone()),
            passwords: passwords.clone(),
            codes,
            clock: clock.clone(),
        };
        let time = Arc::new(ManualClock::default());
        let limiter = Arc::new(RateLimiter::new(time.clone()));
        let registration = RegistrationService::new(&approved, ports);
        let logins = LoginPorts {
            credentials: Arc::new(store.clone()),
            sessions: Arc::new(store.clone()),
            passwords: passwords.clone(),
            tokens: tokens.clone(),
            secrets: secrets.clone(),
            ids: ids.clone(),
            clock: clock.clone(),
            pause: Arc::new(RecordingPause::open()),
        };
        let logins = LoginService::new(limiter.clone(), logins);
        let deletion = DeletionPorts {
            credentials: Arc::new(store.clone()),
            deletion: Arc::new(store.clone()),
            ids: ids.clone(),
            clock: clock.clone(),
        };
        let sessions = SessionPorts {
            store: Arc::new(store.clone()),
            reader: Arc::new(store.clone()),
            tokens: tokens.clone(),
            secrets,
            ids,
            clock: clock.clone(),
        };
        let readiness = Arc::new(ReadinessService::new(Arc::new(approved)));
        let state = AppState::new(AppServices {
            readiness: readiness.clone(),
            request_ids: RequestIdService::new(Arc::new(SequentialIds::new(series))),
            authentication: AuthenticationService::new(tokens.clone(), limiter.clone()),
            registration,
            profiles: ProfileService::new(Arc::new(store.clone())),
            deletions: UserDeletionService::new(&logins, deletion),
            logins,
            sessions: SessionService::new(sessions),
            verification: EmailVerificationService::new(verification),
            resets: PasswordResetService::new(limiter, resets),
        });
        Self {
            execution,
            store,
            clock,
            time,
            tokens,
            readiness,
            emails,
            background,
            state,
        }
    }

    /// The program as it is, on a free port.
    async fn serve(&self) -> Server {
        self.serve_to("127.0.0.1").await
    }

    /// The same, for requests that seem to come from this address.
    async fn serve_to(&self, address: &str) -> Server {
        let peer = PeerAddress::new(address.parse().unwrap());
        let app = crate::router(self.state.clone()).layer(Extension(peer));
        Server::start(app).await
    }
}

/// Test-only routes behind the real middleware.
fn with_routes(routes: Router<AppState>) -> Router {
    crate::router::assemble(routes, Fixture::new().state)
}

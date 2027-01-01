use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    InstrumentId, Interval, OrderId, OrderStatus, SecurityId, SessionId, TimeRange, UserId,
};
use time::OffsetDateTime;

use super::{
    FakeAccountProvider, FakeExecutionProvider, FakeHistoricalProvider, FakeInstrumentProvider,
    FakeLiveProvider, FixedClock, InMemoryStore, Mode, PlannedExecution, SequentialIds,
};
use crate::UnavailableReason;
use crate::ports::{
    AccountPersistence, AccountProvider, CandleRequest, CleanUp, CredentialReader,
    ExecutionProvider, HistoricalDataProvider, IdGenerator as _, InstrumentProvider,
    LiveMarketDataProvider, MarketEvent, OwnCredentialReader, ProviderErrorKind,
    RegistrationUnitOfWorkFactory, ResetStore, SessionReader, SessionStore, UserDeletion,
    UserReader, VerificationStore,
};
use crate::test_support::contracts::{
    AccountProviderHarness, CleanUpHarness, CodeHarness, DeletionHarness, ExecutionHarness,
    FailingExecutionHarness, HistoricalHarness, InstrumentHarness, LiveHarness, PersistenceHarness,
    SessionHarness, StoredCodes, StoredEntry, StoredSession, StoredUser, TradingHarness,
    UnavailableHarness, UserHarness,
};
use crate::test_support::samples::{at, catalogue, depth_update, minute_candles, quote_update};

/// Runs every contract suite against the fakes.
pub struct FakeHarness {
    store: InMemoryStore,
    accounts: Arc<FakeAccountProvider>,
    instruments: Arc<FakeInstrumentProvider>,
    history: Arc<FakeHistoricalProvider>,
    live: Arc<FakeLiveProvider>,
    execution: Arc<FakeExecutionProvider>,
    known: [InstrumentId; 2],
    unknown: InstrumentId,
}

impl FakeHarness {
    pub fn new(lock_limit: Duration) -> Self {
        let ids = SequentialIds::new(u16::MAX);
        let id = || InstrumentId::from_uuid(ids.new_id());
        let known = [id(), id()];
        let unknown = id();
        let store = InMemoryStore::new(lock_limit);
        let accounts = FakeAccountProvider::new(
            Arc::new(store.clone()),
            Arc::new(ids),
            Arc::new(FixedClock::new(at(0))),
        );
        Self {
            store,
            accounts: Arc::new(accounts),
            instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
            history: Arc::new(FakeHistoricalProvider::new(vec![minute_candles(
                known[0], 10,
            )])),
            live: Arc::new(FakeLiveProvider::new(known)),
            execution: Arc::default(),
            known,
            unknown,
        }
    }

    /// The store that the account provider uses, to plan failures.
    pub fn store(&self) -> &InMemoryStore {
        &self.store
    }
}

#[async_trait]
impl PersistenceHarness for FakeHarness {
    fn persistence(&self) -> Arc<dyn AccountPersistence> {
        Arc::new(self.store.clone())
    }

    fn registration(&self) -> Arc<dyn RegistrationUnitOfWorkFactory> {
        Arc::new(self.store.clone())
    }

    fn lock_limit(&self) -> Duration {
        self.store.lock_limit()
    }

    async fn prepare_user(&self, id: UserId) {
        self.store.add_user(id);
    }
}

#[async_trait]
impl UserHarness for FakeHarness {
    fn users(&self) -> Arc<dyn UserReader> {
        Arc::new(self.store.clone())
    }

    async fn stored_user(&self, id: UserId) -> Option<StoredUser> {
        let mut registered = self.store.registered().into_iter();
        let found = registered.find(|r| r.user.id == id)?;
        Some(StoredUser {
            password_hash: found.user.password_hash.reveal().to_owned(),
            notice_version: found.user.notice_version.to_owned(),
            watchlists: found
                .watchlists
                .iter()
                .map(|w| (w.id, w.name.to_owned()))
                .collect(),
            sessions: found.sessions,
            records: found.records,
        })
    }
}

#[async_trait]
impl SessionHarness for FakeHarness {
    fn sessions(&self) -> Arc<dyn SessionStore> {
        Arc::new(self.store.clone())
    }

    fn session_reader(&self) -> Arc<dyn SessionReader> {
        Arc::new(self.store.clone())
    }

    fn credentials(&self) -> Arc<dyn CredentialReader> {
        Arc::new(self.store.clone())
    }

    fn own_credentials(&self) -> Arc<dyn OwnCredentialReader> {
        Arc::new(self.store.clone())
    }

    async fn stored_session(&self, id: SessionId) -> Option<StoredSession> {
        self.store.session(id)
    }
}

#[async_trait]
impl CodeHarness for FakeHarness {
    fn verification(&self) -> Arc<dyn VerificationStore> {
        Arc::new(self.store.clone())
    }

    fn resets(&self) -> Arc<dyn ResetStore> {
        Arc::new(self.store.clone())
    }

    async fn stored_codes(&self, id: UserId) -> Option<StoredCodes> {
        self.store.codes(id)
    }
}

#[async_trait]
impl DeletionHarness for FakeHarness {
    fn deletion(&self) -> Arc<dyn UserDeletion> {
        Arc::new(self.store.clone())
    }

    async fn stored_entries(&self) -> Vec<StoredEntry> {
        self.store.entries()
    }
}

#[async_trait]
impl CleanUpHarness for FakeHarness {
    fn clean_up(&self) -> Arc<dyn CleanUp> {
        Arc::new(self.store.clone())
    }

    async fn let_it_be(&self, now: OffsetDateTime) {
        self.store.set_time(now);
    }
}

#[async_trait]
impl TradingHarness for FakeHarness {
    async fn prepare_listing(&self, id: InstrumentId, security_id: SecurityId) {
        self.store.add_listing(id, security_id);
    }

    async fn order_history(&self, id: OrderId) -> Vec<(Option<OrderStatus>, OrderStatus)> {
        self.store.order_history(id)
    }
}

impl AccountProviderHarness for FakeHarness {
    fn provider(&self) -> Arc<dyn AccountProvider> {
        self.accounts.clone()
    }
}

impl InstrumentHarness for FakeHarness {
    fn provider(&self) -> Arc<dyn InstrumentProvider> {
        self.instruments.clone()
    }
}

impl HistoricalHarness for FakeHarness {
    fn provider(&self) -> Arc<dyn HistoricalDataProvider> {
        self.history.clone()
    }

    fn request(&self) -> CandleRequest {
        CandleRequest {
            instrument_id: self.known[0],
            interval: Interval::OneMinute,
            range: TimeRange::new(at(0), at(300)).unwrap(),
        }
    }

    fn empty_range(&self) -> TimeRange {
        TimeRange::new(at(-300), at(0)).unwrap()
    }

    fn unknown_instrument(&self) -> InstrumentId {
        self.unknown
    }
}

#[async_trait]
impl LiveHarness for FakeHarness {
    fn provider(&self) -> Arc<dyn LiveMarketDataProvider> {
        self.live.clone()
    }

    fn instruments(&self) -> [InstrumentId; 2] {
        self.known
    }

    fn unknown_instrument(&self) -> InstrumentId {
        self.unknown
    }

    async fn move_market(&self, id: InstrumentId) {
        let quote = MarketEvent::Quote(quote_update(id, at(1)));
        self.live.publish(quote);
        let depth = MarketEvent::Depth(depth_update(id, at(1)));
        self.live.publish(depth);
    }

    async fn lose_feed(&self) {
        self.live.lose_feed();
    }

    async fn active_subscriptions(&self) -> usize {
        self.live.active_subscriptions()
    }
}

impl ExecutionHarness for FakeHarness {
    fn provider(&self) -> Arc<dyn ExecutionProvider> {
        self.execution.clone()
    }
}

#[async_trait]
impl FailingExecutionHarness for FakeHarness {
    async fn lose_next_answer(&self, executed: bool) {
        self.execution
            .plan(PlannedExecution::AnswerLost { executed });
    }

    async fn refuse_next_order(&self) {
        self.execution.plan(PlannedExecution::NotExecuted(
            ProviderErrorKind::Unavailable,
        ));
    }

    async fn executed_orders(&self) -> usize {
        self.execution.executions().len()
    }
}

/// The same fakes, all unavailable for one reason.
pub struct UnavailableFakes(FakeHarness);

impl UnavailableFakes {
    pub fn new(reason: UnavailableReason) -> Self {
        let fakes = FakeHarness::new(Duration::from_secs(1));
        let mode = Mode::Unavailable(reason);
        fakes.accounts.set_mode(mode);
        fakes.instruments.set_mode(mode);
        fakes.history.set_mode(mode);
        fakes.live.set_mode(mode);
        fakes.execution.set_mode(mode);
        Self(fakes)
    }
}

impl UnavailableHarness for UnavailableFakes {
    fn instruments(&self) -> Arc<dyn InstrumentProvider> {
        self.0.instruments.clone()
    }

    fn history(&self) -> Arc<dyn HistoricalDataProvider> {
        self.0.history.clone()
    }

    fn live(&self) -> Arc<dyn LiveMarketDataProvider> {
        self.0.live.clone()
    }

    fn execution(&self) -> Arc<dyn ExecutionProvider> {
        self.0.execution.clone()
    }

    fn accounts(&self) -> Arc<dyn AccountProvider> {
        self.0.accounts.clone()
    }
}

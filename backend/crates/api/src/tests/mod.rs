//! Most tests send real HTTP to a server on a free port. The server belongs to the runtime
//! of its test and ends with it, whether the test passes or fails.

mod body;
mod client;
mod health;
mod log;
mod openapi;
mod problem;
mod request_id;

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use application::test_support::fakes::{
    FakeAccountProvider, FakeExecutionProvider, FakeHistoricalProvider, FakeInstrumentProvider,
    FakeLiveProvider, FixedClock, InMemoryStore, SequentialIds,
};
use application::test_support::samples::{at, catalogue};
use application::{
    ApprovedProviders, MarketDataMode, Providers, ReadinessService, RequestIdService,
};
use axum::Router;

use crate::AppState;
use client::Server;

/// Services over working fakes, which can be made unavailable through `execution`.
struct Fixture {
    execution: Arc<FakeExecutionProvider>,
    readiness: Arc<ReadinessService>,
    state: AppState,
}

impl Fixture {
    fn new() -> Self {
        // Its own IDs for every server, so that the shared log can tell requests apart.
        static SERIES: AtomicU16 = AtomicU16::new(2);
        let series = SERIES.fetch_add(1, Ordering::Relaxed);
        let execution = Arc::new(FakeExecutionProvider::default());
        let account = FakeAccountProvider::new(
            Arc::new(InMemoryStore::new(Duration::from_secs(1))),
            Arc::new(SequentialIds::new(1)),
            Arc::new(FixedClock::new(at(0))),
        );
        let providers = Providers {
            instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
            historical: Some(Arc::new(FakeHistoricalProvider::new(vec![]))),
            live: Some(Arc::new(FakeLiveProvider::new([]))),
            execution: execution.clone(),
            account: Arc::new(account),
        };
        let approved = ApprovedProviders::approve(providers, MarketDataMode::Simulated, None);
        let readiness = Arc::new(ReadinessService::new(Arc::new(approved.ok().unwrap())));
        let ids = RequestIdService::new(Arc::new(SequentialIds::new(series)));
        Self {
            execution,
            state: AppState::new(readiness.clone(), ids),
            readiness,
        }
    }

    /// The program as it is, on a free port.
    async fn serve(&self) -> Server {
        Server::start(crate::router(self.state.clone())).await
    }
}

/// Test-only routes behind the real middleware.
fn with_routes(routes: Router<AppState>) -> Router {
    crate::router::assemble(routes, Fixture::new().state)
}

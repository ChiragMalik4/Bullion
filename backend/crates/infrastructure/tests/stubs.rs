//! The adapters that ship with the server but do not work yet: each must admit it. Only the
//! account provider works; its tests are in `virtual_account.rs`.
#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;
use std::time::Duration;

use application::ports::{
    AccountProvider, ExecutionProvider, HistoricalDataProvider, InstrumentProvider,
    LiveMarketDataProvider,
};
use application::test_support::contracts::{self, UnavailableHarness};
use application::test_support::fakes::{FixedClock, InMemoryStore, SequentialIds};
use application::test_support::samples::at;
use application::{
    ApprovedProviders, Capability, DataKind, Feature, FeatureStatus, MarketDataMode, Providers,
    UnavailableReason,
};
use infrastructure::{
    LocalInstrumentAdapter, PaperExecutionAdapter, SimulatedLiveAdapter, SyntheticHistoryAdapter,
    VirtualAccountAdapter,
};

struct Stubs;

impl UnavailableHarness for Stubs {
    fn instruments(&self) -> Arc<dyn InstrumentProvider> {
        Arc::new(LocalInstrumentAdapter::new().unwrap())
    }

    fn history(&self) -> Arc<dyn HistoricalDataProvider> {
        Arc::new(SyntheticHistoryAdapter::new().unwrap())
    }

    fn live(&self) -> Arc<dyn LiveMarketDataProvider> {
        Arc::new(SimulatedLiveAdapter::new().unwrap())
    }

    fn execution(&self) -> Arc<dyn ExecutionProvider> {
        Arc::new(PaperExecutionAdapter::new().unwrap())
    }

    fn accounts(&self) -> Arc<dyn AccountProvider> {
        Arc::new(VirtualAccountAdapter::new(
            Arc::new(InMemoryStore::new(Duration::from_secs(1))),
            Arc::new(SequentialIds::new(0)),
            Arc::new(FixedClock::new(at(0))),
        ))
    }
}

macro_rules! run {
    // Not a stub any more.
    (unavailable::the_account_provider_refuses) => {};
    ($suite:ident :: $case:ident) => {
        #[tokio::test]
        async fn $case() {
            contracts::in_time(contracts::$suite::$case(&Stubs)).await;
        }
    };
}
application::unavailable_contract!(run);

#[test]
fn every_stub_reports_that_it_is_not_implemented() {
    let stub = UnavailableReason::NotImplemented;
    let instruments = Stubs.instruments().capabilities().features;
    assert_eq!(instruments, Capability::Unavailable(stub));
    let history = Stubs.history().capabilities().features;
    assert_eq!(history, Capability::Unavailable(stub));
    let live = Stubs.live().capabilities().features;
    assert_eq!(live, Capability::Unavailable(stub));
    let execution = Stubs.execution().capabilities().features;
    assert_eq!(execution, Capability::Unavailable(stub));
}

/// The data-mode policy relies on this, so a stub must declare it as well.
#[test]
fn the_market_data_stubs_declare_simulated_data() {
    let history = Stubs.history().capabilities().data_kind;
    assert_eq!(history, DataKind::Simulated);
    let live = Stubs.live().capabilities().data_kind;
    assert_eq!(live, DataKind::Simulated);
}

fn approve(mode: MarketDataMode) -> Option<ApprovedProviders> {
    let providers = Providers {
        instruments: Stubs.instruments(),
        historical: Some(Stubs.history()),
        live: Some(Stubs.live()),
        execution: Stubs.execution(),
        account: Stubs.accounts(),
    };
    ApprovedProviders::approve(providers, mode, None).ok()
}

/// The example in `API_SPECIFICATION` §5.1. Accounts alone are not enough for trading.
#[test]
fn no_feature_works_with_the_stubs() {
    let stub = FeatureStatus::Unavailable(UnavailableReason::NotImplemented);
    let no_trading = FeatureStatus::Unavailable(UnavailableReason::DependencyUnavailable);
    let approved = approve(MarketDataMode::Simulated).unwrap();
    assert_eq!(
        approved.feature_report().entries(),
        [
            (Feature::Instruments, stub),
            (Feature::HistoricalData, stub),
            (Feature::LiveQuotes, stub),
            (Feature::MarketDepth, stub),
            (Feature::Trading, no_trading),
        ]
    );
}

#[test]
fn the_stubs_are_refused_in_real_mode() {
    assert!(approve(MarketDataMode::Real).is_none());
}

//! The account provider `virtual` with the in-memory storage. It never sees which storage it
//! has; `tests/postgres` repeats the cases with the real one.
#![allow(clippy::unwrap_used, reason = "test code")]

mod postponed;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use application::ports::{
    AccountError, AccountPersistence, AccountProvider, OrderCheck, RegistrationUnitOfWorkFactory,
    ResetRequest,
};
use application::test_support::contracts::{self, AccountProviderHarness, PersistenceHarness};
use application::test_support::fakes::{FixedClock, InMemoryStore, SequentialIds};
use application::test_support::samples::{Samples, at, quantity};
use application::{AccountFeatures, AccountKind, Capability, Currency};
use async_trait::async_trait;
use domain::{Money, SecurityId, Side, UserId};
use infrastructure::VirtualAccountAdapter;

use postponed::{skip, unless_postponed};

struct Harness {
    store: InMemoryStore,
    provider: Arc<dyn AccountProvider>,
}

impl Harness {
    fn new() -> Self {
        let store = InMemoryStore::new(Duration::from_millis(200));
        let provider = VirtualAccountAdapter::new(
            Arc::new(store.clone()),
            Arc::new(SequentialIds::new(u16::MAX)),
            Arc::new(FixedClock::new(at(0))),
        );
        Self {
            store,
            provider: Arc::new(provider),
        }
    }
}

#[async_trait]
impl PersistenceHarness for Harness {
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

impl AccountProviderHarness for Harness {
    fn provider(&self) -> Arc<dyn AccountProvider> {
        self.provider.clone()
    }
}

macro_rules! run {
    ($suite:ident :: $case:ident) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $case() {
            contracts::in_time(contracts::$suite::$case(&Harness::new())).await;
        }
    };
}

macro_rules! run_possible {
    ($suite:ident :: $case:ident) => {
        unless_postponed!(run, skip, $suite::$case);
    };
}
application::account_provider_contract!(run_possible);
application::account_holdings_contract!(run_possible);

/// The four suites about accounts: 31 cases run with PostgreSQL, and 29 wait. A new case has
/// to be added to one of these numbers, and a wrong name in the list changes both.
#[test]
fn every_case_either_runs_or_is_postponed() {
    let mut running = BTreeSet::new();
    let mut waiting = BTreeSet::new();
    macro_rules! note_running {
        ($suite:ident :: $case:ident) => {
            assert!(running.insert((stringify!($suite), stringify!($case))));
        };
    }
    macro_rules! note_waiting {
        ($suite:ident :: $case:ident) => {
            assert!(waiting.insert((stringify!($suite), stringify!($case))));
        };
    }
    macro_rules! sort {
        ($suite:ident :: $case:ident) => {
            unless_postponed!(note_running, note_waiting, $suite::$case);
        };
    }
    application::account_persistence_contract!(sort);
    application::account_provider_contract!(sort);
    application::account_holdings_contract!(sort);
    application::trading_persistence_contract!(sort);
    assert!(running.is_disjoint(&waiting));
    assert_eq!((running.len(), waiting.len()), (26 + 5, 6 + 4 + 19));
}

#[test]
fn it_offers_accounts_without_a_reset() {
    let expected = Capability::Available(AccountFeatures {
        account_kind: AccountKind::Paper,
        currency: Currency::Inr,
        max_active_portfolios: 1,
        portfolio_reset: false,
    });
    let h = Harness::new();
    assert_eq!(h.provider.capabilities().features, expected);
}

/// They belong to Phase 7. None of them invents an answer or changes anything.
#[tokio::test]
async fn operations_that_need_holdings_are_refused() {
    let h = Harness::new();
    let samples = Samples::default();
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let mut tx = h.registration().begin().await.unwrap();
    let capital = Money::from_paise(100);
    let opened = h.provider.open_account(tx.new_account(), account, capital);
    let portfolio = opened.await.unwrap();
    tx.commit().await.unwrap();

    let id = portfolio.data().id;
    let mut tx = h.provider.lock_for_management(account.id).await.unwrap();
    let check = OrderCheck {
        portfolio_id: id,
        security_id: samples.id(SecurityId::from_uuid),
        side: Side::Buy,
        quantity: quantity(1),
        cash_change: Money::ZERO,
    };
    let checked = h.provider.check_order(tx.store(), check).await;
    assert_eq!(checked, Err(AccountError::Unsupported));
    let request = ResetRequest {
        expected_portfolio_id: id,
        capital,
        closing_quotes: Vec::new(),
    };
    let reset = h.provider.reset_portfolio(tx.store(), request).await;
    assert_eq!(reset, Err(AccountError::Unsupported));
    let active = tx.store().active_portfolio().await;
    assert_eq!(active, Ok(Some(portfolio)));
    let holdings = h.provider.get_holdings(account.id, id).await;
    assert_eq!(holdings, Err(AccountError::Unsupported));
}

/// The transaction would still commit: nothing was sent to the storage.
#[tokio::test]
async fn an_impossible_capital_is_refused_before_anything_is_stored() {
    let h = Harness::new();
    let account = Samples::default().account();
    h.prepare_user(account.user_id).await;
    let mut tx = h.registration().begin().await.unwrap();
    for paise in [0, -1] {
        let capital = Money::from_paise(paise);
        let opened = h
            .provider()
            .open_account(tx.new_account(), account, capital)
            .await;
        assert!(matches!(opened, Err(AccountError::Domain(_))), "{opened:?}");
    }
    tx.commit().await.unwrap();
    let locked = h.provider.lock_for_order(account.id).await;
    assert_eq!(locked.err(), Some(AccountError::NotFound));
}

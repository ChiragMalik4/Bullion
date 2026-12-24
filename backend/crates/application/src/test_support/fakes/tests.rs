//! Runs the contract suites against the fakes, with a clock that jumps ahead instead of
//! waiting, and tests what only the fakes can do: failures at a chosen moment.

use std::sync::Arc;
use std::time::Duration;

use domain::{Freshness, InstrumentId};

use super::*;
use crate::ports::{
    AccountError, AccountPersistence as _, CommitError, IdGenerator as _, QuoteSource as _,
    RepositoryError, UnitOfWorkError,
};
use crate::test_support::contracts::persistence::{
    PURCHASE_STEPS, assert_stored, begin_order, purchase_step, register, trader, write_purchase,
};
use crate::test_support::contracts::{self, PersistenceHarness as _};
use crate::test_support::samples::{Samples, at, quote, quote_update, spend};

const LOCK_LIMIT: Duration = Duration::from_secs(2);
const CAPITAL: i64 = 1_000_000;

macro_rules! run {
    ($suite:ident :: $case:ident) => {
        #[tokio::test(start_paused = true)]
        async fn $case() {
            let harness = FakeHarness::new(LOCK_LIMIT);
            contracts::in_time(contracts::$suite::$case(&harness)).await;
        }
    };
}

mod persistence_contract {
    use super::*;
    crate::account_persistence_contract!(run);
    crate::trading_persistence_contract!(run);
}

/// A harness whose store the test can break.
fn breakable() -> (FakeHarness, InMemoryStore) {
    let harness = FakeHarness::new(LOCK_LIMIT);
    let store = harness.store().clone();
    (harness, store)
}

#[tokio::test(start_paused = true)]
async fn a_transaction_that_cannot_start_leaves_no_lock() {
    let (h, store) = breakable();
    let (account, _) = register(&h, &Samples::default(), CAPITAL).await;
    let unavailable = AccountError::Repository(RepositoryError::Unavailable);

    store.fail_next_begin();
    let begun = store.begin_for_order(account.id).await;
    assert_eq!(begun.err(), Some(unavailable));
    store.fail_next_begin();
    let begun = store.begin_for_management(account.id).await;
    assert_eq!(begun.err(), Some(unavailable));
    store.fail_next_begin();
    let begun = h.registration().begin().await;
    assert_eq!(begun.err(), Some(UnitOfWorkError::Unavailable));

    assert!(store.begin_for_order(account.id).await.is_ok());
}

/// The storage fails at each write in turn, although the write itself is valid.
#[tokio::test(start_paused = true)]
async fn a_storage_failure_at_any_step_stores_nothing() {
    let (h, store) = breakable();
    let samples = Samples::default();
    let trader = trader(&h, &samples, CAPITAL).await;
    let purchase = samples.purchase(&trader, &trader.portfolio, None, 3);
    for failing in 0..PURCHASE_STEPS {
        let mut tx = begin_order(&store, trader.account.id).await;
        store.fail_operation_after(failing);
        for step in 0..=failing {
            let written = purchase_step(&mut *tx, &purchase, step).await;
            let failed = Err(RepositoryError::Unavailable);
            assert_eq!(written, if step == failing { failed } else { Ok(()) });
        }
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        assert_stored(&h, &purchase, false).await;
    }
}

/// The caller learns the same in both cases. Only a new transaction shows the truth, and
/// the idempotency key makes repeating the request safe.
#[tokio::test(start_paused = true)]
async fn an_unknown_commit_is_resolved_by_reading_again() {
    for (fault, stored) in [
        (CommitFault::LostAfterStoring, true),
        (CommitFault::LostBeforeStoring, false),
    ] {
        let (h, store) = breakable();
        let samples = Samples::default();
        let trader = trader(&h, &samples, CAPITAL).await;
        let purchase = samples.purchase(&trader, &trader.portfolio, None, 3);
        let mut tx = begin_order(&store, trader.account.id).await;
        write_purchase(&mut *tx, &purchase).await;
        store.lose_next_commit(fault);
        assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
        assert_stored(&h, &purchase, stored).await;

        // The user repeats the request.
        let mut tx = begin_order(&store, trader.account.id).await;
        let key = purchase.received.client_order_id();
        let found = tx.orders().find_by_client_order_id(key).await.unwrap();
        assert_eq!(found.is_some(), stored);
        if !stored {
            write_purchase(&mut *tx, &purchase).await;
        }
        tx.commit().await.unwrap();
        assert_stored(&h, &purchase, true).await;
    }
}

#[tokio::test(start_paused = true)]
async fn an_unknown_registration_or_reset_is_resolved_by_reading_again() {
    for (fault, stored) in [
        (CommitFault::LostAfterStoring, true),
        (CommitFault::LostBeforeStoring, false),
    ] {
        let (h, store) = breakable();
        let samples = Samples::default();
        let account = samples.account();
        store.add_user(account.user_id);
        let mut tx = h.registration().begin().await.unwrap();
        let inserted = tx.new_account().insert_account(account).await;
        assert!(inserted.is_ok());
        store.lose_next_commit(fault);
        assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
        let begun = store.begin_for_management(account.id).await;
        assert_eq!(begun.is_ok(), stored);

        let (account, before) = register(&h, &samples, CAPITAL).await;
        let after = spend(&before, 1);
        let mut tx = store.begin_for_management(account.id).await.unwrap();
        tx.store().portfolios().save(&after, 1).await.unwrap();
        store.lose_next_commit(fault);
        assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
        let mut tx = store.begin_for_management(account.id).await.unwrap();
        let active = tx.store().active_portfolio().await;
        assert_eq!(active, Ok(Some(if stored { after } else { before })));
    }
}

/// A transaction that already failed is certainly not stored, whatever happens to its
/// commit.
#[tokio::test(start_paused = true)]
async fn a_failed_transaction_never_has_an_unknown_outcome() {
    let (h, store) = breakable();
    let samples = Samples::default();
    let (account, portfolio) = register(&h, &samples, CAPITAL).await;
    let mut tx = store.begin_for_management(account.id).await.unwrap();
    let inserted = tx.store().portfolios().insert(&portfolio).await;
    assert_eq!(inserted, Err(RepositoryError::Duplicate));
    store.lose_next_commit(CommitFault::LostAfterStoring);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
}

#[tokio::test]
async fn separate_stores_share_nothing_and_clones_share_everything() {
    let (h, store) = breakable();
    let (account, _) = register(&h, &Samples::default(), CAPITAL).await;
    assert!(store.clone().begin_for_order(account.id).await.is_ok());
    let other = InMemoryStore::new(LOCK_LIMIT);
    let begun = other.begin_for_order(account.id).await;
    assert_eq!(begun.err(), Some(AccountError::NotFound));
}

#[test]
fn ids_are_repeatable_and_series_do_not_overlap() {
    let ids = |series| {
        let ids = SequentialIds::new(series);
        [ids.new_id(), ids.new_id(), ids.new_id()]
    };
    assert_eq!(ids(1), ids(1));
    assert!(ids(1).is_sorted());
    assert!(ids(1).iter().all(|id| id.get_version_num() == 7));
    assert!(ids(1).iter().all(|id| !ids(2).contains(id)));
}

#[test]
fn the_quote_source_keeps_the_latest_quote() {
    let id = Samples::default().id(InstrumentId::from_uuid);
    let quotes = Arc::new(FixedQuotes::default());
    assert_eq!(quotes.latest_quote(id), None);
    quotes.set(quote(id));
    let next = quote_update(id, at(9)).into_quote(2, Freshness::Fresh);
    let next = next.unwrap();
    quotes.set(next.clone());
    assert_eq!(quotes.latest_quote(id), Some(next));
}

#[test]
fn the_clock_moves_only_when_set() {
    use crate::ports::Clock as _;

    let clock = FixedClock::new(at(1));
    assert_eq!(clock.now(), at(1));
    clock.set(at(2));
    assert_eq!(clock.now(), at(2));
}

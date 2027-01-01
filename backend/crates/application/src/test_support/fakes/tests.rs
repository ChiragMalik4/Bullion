//! Runs the contract suites against the fakes, with a clock that jumps ahead instead of
//! waiting, and tests what only the fakes can do: failures at a chosen moment.

use std::sync::Arc;
use std::time::Duration;

use domain::{AuditEntryId, Freshness, InstrumentId, RejectionCode, SecurityId, Side};

use super::*;
use crate::ports::{
    AccountError, AccountPersistence as _, CommitError, Deletion, DeletionOrder, ExecutionContext,
    ExecutionError, ExecutionOutcome, ExecutionProvider as _, HistoricalDataProvider as _,
    IdGenerator as _, InstrumentProvider as _, MarketEvent, MarketSnapshot, OrderIntent,
    ProviderErrorKind, QuoteSource as _, RepositoryError, SessionStart, SessionStore as _,
    UnitOfWorkError, UserDeletion as _, UserDeletionError,
};
use crate::test_support::contracts::persistence::{
    PURCHASE_STEPS, assert_stored, begin_order, purchase_step, register, trader, write_purchase,
};
use crate::test_support::contracts::{self, HistoricalHarness as _, PersistenceHarness as _};
use crate::test_support::samples::{
    ASK, BID, Samples, at, catalogue, minute_candles, price, quote, quote_update, quote_with, spend,
};
use crate::{Capability, UnavailableReason};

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
    crate::user_registration_contract!(run);
    crate::session_persistence_contract!(run);
    crate::code_persistence_contract!(run);
    crate::user_deletion_contract!(run);
    crate::clean_up_contract!(run);
}

mod account_contract {
    use super::*;
    crate::account_provider_contract!(run);
    crate::account_holdings_contract!(run);
}

mod instrument_contract {
    use super::*;
    crate::instrument_contract!(run);
}

mod historical_contract {
    use super::*;
    crate::historical_contract!(run);
}

mod live_contract {
    use super::*;
    crate::live_contract!(run);
}

mod execution_contract {
    use super::*;
    crate::execution_contract!(run);
    crate::execution_failure_contract!(run);
}

mod unavailable_contract {
    use super::*;

    macro_rules! run_each {
        ($suite:ident :: $case:ident) => {
            #[tokio::test]
            async fn $case() {
                for reason in [
                    UnavailableReason::NotImplemented,
                    UnavailableReason::Disabled,
                    UnavailableReason::NotSupported,
                    UnavailableReason::Starting,
                    UnavailableReason::DependencyUnavailable,
                ] {
                    let harness = UnavailableFakes::new(reason);
                    contracts::in_time(contracts::$suite::$case(&harness)).await;
                }
            }
        };
    }
    crate::unavailable_contract!(run_each);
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

/// A deletion can fail before it has a result, and its commit can be lost.
#[tokio::test(start_paused = true)]
async fn a_failed_or_unknown_deletion_is_resolved_by_reading_again() {
    let (h, store) = breakable();
    let samples = Samples::default();
    let mut users = Vec::new();
    for _ in 0..2 {
        let (account, portfolio) = register(&h, &samples, CAPITAL).await;
        let session = samples.session();
        let hash = store.password_hash(account.user_id).unwrap();
        let started = store.start(account.user_id, &hash, &session);
        assert_eq!(started.await, Ok(SessionStart::Started));
        users.push((account, portfolio, session, hash));
    }
    for ((account, portfolio, session, hash), fault) in users.iter().zip([
        CommitFault::LostBeforeStoring,
        CommitFault::LostAfterStoring,
    ]) {
        let stored = async || {
            let mut tx = store.begin_for_management(account.id).await.ok()?;
            tx.store().active_portfolio().await.unwrap()
        };
        let order = DeletionOrder {
            user_id: account.user_id,
            session_id: session.id,
            compared: hash,
            entry_id: samples.id(AuditEntryId::from_uuid),
            now: at(1),
        };
        let entries = store.entries().len();
        store.fail_next_begin();
        let deleted = store.delete(&order).await;
        assert_eq!(deleted, Err(UserDeletionError::Unavailable));
        store.fail_operation_after(0);
        let deleted = store.delete(&order).await;
        assert_eq!(deleted, Err(UserDeletionError::Unavailable));
        assert_eq!(stored().await, Some(*portfolio));
        assert_eq!(store.entries().len(), entries);

        store.lose_next_commit(fault);
        let deleted = store.delete(&order).await;
        assert_eq!(deleted, Err(UserDeletionError::OutcomeUnknown));
        // Everything or nothing, and no lock either way.
        let is_gone = fault == CommitFault::LostAfterStoring;
        assert_eq!(stored().await.is_none(), is_gone);
        assert_eq!(store.codes(account.user_id).is_none(), is_gone);
        assert_eq!(store.session(session.id).is_none(), is_gone);
        assert_eq!(store.entries().len(), entries + usize::from(is_gone));
        let expected = if is_gone {
            Deletion::UnknownUser
        } else {
            Deletion::Deleted
        };
        assert_eq!(store.delete(&order).await, Ok(expected));
        assert_eq!(store.entries().len(), entries + 1);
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

/// What `OrderService` must do later: roll back and store nothing, above all no
/// rejection, because the order may have been executed.
#[tokio::test(start_paused = true)]
async fn an_order_with_an_unknown_execution_is_rolled_back() {
    for executed in [true, false] {
        let (h, store) = breakable();
        let samples = Samples::default();
        let trader = trader(&h, &samples, CAPITAL).await;
        let purchase = samples.purchase(&trader, &trader.portfolio, None, 3);
        let execution = FakeExecutionProvider::default();
        execution.plan(PlannedExecution::AnswerLost { executed });

        let mut tx = begin_order(&store, trader.account.id).await;
        purchase_step(&mut *tx, &purchase, 0).await.unwrap();
        let context = ExecutionContext {
            quote: quote(trader.instrument_id),
            at: at(2),
        };
        let intent = OrderIntent::from(&purchase.received);
        let result = execution.execute(intent, context).await;
        let Err(ExecutionError::OutcomeUnknown(error)) = result else {
            panic!("reported as known: {result:?}");
        };
        assert_eq!(error.kind, ProviderErrorKind::Timeout);
        tx.rollback().await.unwrap();
        assert_stored(&h, &purchase, false).await;
        assert_eq!(execution.executions().len(), usize::from(executed));
    }
}

#[tokio::test]
async fn execution_fills_at_the_opposite_side_of_the_quote_or_as_planned() {
    let samples = Samples::default();
    let account = samples.account();
    let trader = crate::test_support::samples::Trader {
        account,
        portfolio: samples.portfolio(account.id, CAPITAL),
        instrument_id: samples.id(InstrumentId::from_uuid),
        security_id: samples.id(SecurityId::from_uuid),
    };
    let id = trader.instrument_id;
    let execution = FakeExecutionProvider::default();
    let execute = |side, quote| {
        let intent = OrderIntent::from(&samples.order(&trader, side, 2).0);
        execution.execute(intent, ExecutionContext { quote, at: at(5) })
    };
    for (side, expected) in [(Side::Buy, ASK), (Side::Sell, BID)] {
        let Ok(ExecutionOutcome::Filled(fill)) = execute(side, quote(id)).await else {
            panic!("not filled");
        };
        assert_eq!(fill.price(), price(expected));
    }
    let unavailable = ExecutionOutcome::Rejected(RejectionCode::QuoteUnavailable);
    let without_ask = quote_with(id, 0, true, false);
    assert_eq!(execute(Side::Buy, without_ask).await, Ok(unavailable));
    let without_bid = quote_with(id, 0, false, true);
    assert_eq!(execute(Side::Sell, without_bid).await, Ok(unavailable));

    let code = RejectionCode::InsufficientFunds;
    execution.plan(PlannedExecution::Reject(code));
    let rejected = execute(Side::Buy, quote(id)).await;
    assert_eq!(rejected, Ok(ExecutionOutcome::Rejected(code)));
    execution.set_mode(Mode::Failing(ProviderErrorKind::Timeout));
    let failed = execute(Side::Buy, quote(id)).await;
    assert!(matches!(failed, Err(ExecutionError::NotExecuted(_))));
    assert_eq!(execution.executions().len(), 2);
}

#[tokio::test]
async fn the_mode_changes_while_running() {
    let provider = FakeInstrumentProvider::new(catalogue());
    let is_available =
        |p: &FakeInstrumentProvider| matches!(p.capabilities().features, Capability::Available(_));
    provider.set_mode(Mode::Unavailable(UnavailableReason::Starting));
    assert!(!is_available(&provider));
    provider.set_mode(Mode::Failing(ProviderErrorKind::RateLimited));
    assert!(is_available(&provider));
    let error = provider.fetch_catalogue().await.unwrap_err();
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    assert!(error.retryable);
    provider.set_mode(Mode::Working);
    assert!(provider.fetch_catalogue().await.is_ok());
}

/// The same provider serves several instruments without mixing them up.
#[tokio::test]
async fn history_belongs_to_its_instrument() {
    let samples = Samples::default();
    let [first, second] = [(); 2].map(|()| samples.id(InstrumentId::from_uuid));
    let series = vec![minute_candles(first, 3), minute_candles(second, 5)];
    let provider = FakeHistoricalProvider::new(series.clone());
    for series in series {
        let mut request = FakeHarness::new(LOCK_LIMIT).request();
        request.instrument_id = series.instrument_id();
        assert_eq!(provider.get_candles(request).await, Ok(series));
    }
}

#[tokio::test]
async fn a_snapshot_is_empty_until_something_is_published() {
    use crate::ports::LiveMarketDataProvider as _;

    let id = Samples::default().id(InstrumentId::from_uuid);
    let provider = FakeLiveProvider::new([id]);
    let empty = MarketSnapshot {
        quote: None,
        depth: None,
    };
    assert_eq!(provider.snapshot(id).await, Ok(empty));
    let update = quote_update(id, at(3));
    provider.publish(MarketEvent::Quote(update.clone()));
    assert_eq!(provider.snapshot(id).await.unwrap().quote, Some(update));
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

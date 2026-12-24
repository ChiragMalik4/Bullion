//! A provider that does not work says so in its capabilities and refuses every operation
//! with a typed error. It never invents data.

use std::collections::HashSet;
use std::time::Duration;

use domain::{InstrumentId, Interval, Money, SecurityId, Side, TimeRange};

use super::UnavailableHarness;
use crate::ports::{
    AccountError, AccountPersistence as _, CandleRequest, Channel, ExecutionContext,
    ExecutionError, OrderCheck, OrderIntent, ProviderError, ProviderErrorKind,
    RegistrationUnitOfWorkFactory as _, RepositoryError, ResetRequest, SubscriptionRequest,
};
use crate::test_support::fakes::InMemoryStore;
use crate::test_support::samples::{Samples, Trader, at, quantity, quote};
use crate::{Capability, UnavailableReason};

fn reason<T>(features: &Capability<T>) -> UnavailableReason {
    match features {
        Capability::Unavailable(reason) => *reason,
        Capability::Available(_) => panic!("the provider claims to be available"),
    }
}

/// Whether the reason will not go away by itself.
fn is_final(reason: UnavailableReason) -> bool {
    match reason {
        UnavailableReason::NotImplemented
        | UnavailableReason::Disabled
        | UnavailableReason::NotSupported => true,
        UnavailableReason::Starting | UnavailableReason::DependencyUnavailable => false,
    }
}

fn assert_refused(error: Option<ProviderError>, reason: UnavailableReason) {
    let error = error.expect("the operation succeeded");
    let expected = if is_final(reason) {
        ProviderErrorKind::Unsupported
    } else {
        ProviderErrorKind::Unavailable
    };
    assert_eq!(error.kind, expected);
    assert_eq!(error.retryable, !is_final(reason));
}

pub async fn the_instrument_provider_refuses(h: &impl UnavailableHarness) {
    let provider = h.instruments();
    let reason = reason(&provider.capabilities().features);
    assert_refused(provider.fetch_catalogue().await.err(), reason);
}

pub async fn the_historical_provider_refuses(h: &impl UnavailableHarness) {
    let provider = h.history();
    let reason = reason(&provider.capabilities().features);
    let request = CandleRequest {
        instrument_id: Samples::default().id(InstrumentId::from_uuid),
        interval: Interval::OneDay,
        range: TimeRange::new(at(0), at(1)).unwrap(),
    };
    assert_refused(provider.get_candles(request).await.err(), reason);
}

pub async fn the_live_provider_refuses(h: &impl UnavailableHarness) {
    let provider = h.live();
    let reason = reason(&provider.capabilities().features);
    let id = Samples::default().id(InstrumentId::from_uuid);
    let request = SubscriptionRequest {
        instruments: HashSet::from([id]),
        channels: HashSet::from([Channel::Quote]),
    };
    assert_refused(provider.subscribe(request).await.err(), reason);
    assert_refused(provider.snapshot(id).await.err(), reason);
}

/// Nothing was sent anywhere, so the outcome is certain.
pub async fn the_execution_provider_refuses(h: &impl UnavailableHarness) {
    let provider = h.execution();
    let reason = reason(&provider.capabilities().features);
    let samples = Samples::default();
    let trader = sample_trader(&samples);
    let (order, _) = samples.order(&trader, Side::Buy, 1);
    let context = ExecutionContext {
        quote: quote(trader.instrument_id),
        at: at(0),
    };
    let result = provider.execute(OrderIntent::from(&order), context).await;
    let Err(ExecutionError::NotExecuted(error)) = result else {
        panic!("not refused as certainly not executed: {result:?}");
    };
    assert_refused(Some(error), reason);
}

/// Offers working storage to the provider, which must not use it.
pub async fn the_account_provider_refuses(h: &impl UnavailableHarness) {
    let provider = h.accounts();
    let expected = if is_final(reason(&provider.capabilities().features)) {
        AccountError::Unsupported
    } else {
        AccountError::Repository(RepositoryError::Unavailable)
    };
    let samples = Samples::default();
    let trader = sample_trader(&samples);
    let (account, portfolio_id) = (trader.account, trader.portfolio.data().id);
    let capital = Money::from_paise(1);

    let store = InMemoryStore::new(Duration::from_secs(1));
    store.add_user(account.user_id);
    let mut tx = store.begin().await.unwrap();
    let opened = provider.open_account(tx.new_account(), account, capital);
    assert_eq!(opened.await.err(), Some(expected));
    let inserted = tx.new_account().insert_account(account).await;
    let portfolios = inserted.unwrap();
    let portfolio = &trader.portfolio;
    portfolios.portfolios().insert(portfolio).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = store.begin_for_management(account.id).await.unwrap();
    let request = ResetRequest {
        expected_portfolio_id: portfolio_id,
        capital,
        closing_quotes: Vec::new(),
    };
    let reset = provider.reset_portfolio(tx.store(), request).await;
    assert_eq!(reset.err(), Some(expected));
    let check = OrderCheck {
        portfolio_id,
        security_id: trader.security_id,
        side: Side::Buy,
        quantity: quantity(1),
        cash_change: Money::ZERO,
    };
    let checked = provider.check_order(tx.store(), check).await;
    assert_eq!(checked.err(), Some(expected));
    let active = tx.store().active_portfolio().await;
    assert_eq!(active, Ok(Some(trader.portfolio)));

    let locked = provider.lock_for_order(account.id).await;
    assert_eq!(locked.err(), Some(expected));
    let locked = provider.lock_for_management(account.id).await;
    assert_eq!(locked.err(), Some(expected));
    let balances = provider.get_balances(account.id, portfolio_id).await;
    assert_eq!(balances.err(), Some(expected));
    let holdings = provider.get_holdings(account.id, portfolio_id).await;
    assert_eq!(holdings.err(), Some(expected));
}

fn sample_trader(samples: &Samples) -> Trader {
    let account = samples.account();
    Trader {
        account,
        portfolio: samples.portfolio(account.id, 1),
        instrument_id: samples.id(InstrumentId::from_uuid),
        security_id: samples.id(SecurityId::from_uuid),
    }
}

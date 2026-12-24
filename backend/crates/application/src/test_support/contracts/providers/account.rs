use domain::{Balances, Money, Portfolio, PortfolioId, PortfolioStatus, SecurityId, Side};

use super::AccountProviderHarness;
use crate::ports::{
    AccountError, FundsCheck, NewAccount, OrderCheck, RepositoryError, ResetRequest,
};
use crate::test_support::contracts::persistence::{register, stored_portfolio};
use crate::test_support::samples::{Samples, quantity};
use crate::{AccountKind, Capability, Currency};

const CAPITAL: i64 = 100_000;

/// The balances of a portfolio that has not been used yet.
fn unused(capital: i64) -> Balances {
    Balances {
        cash: Money::from_paise(capital),
        realized_pnl_gross: Money::ZERO,
        realized_pnl_net: Money::ZERO,
        charges_total: Money::ZERO,
    }
}

/// Opens an account through the provider and commits.
async fn open(h: &impl AccountProviderHarness, samples: &Samples) -> (NewAccount, Portfolio) {
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let mut tx = h.registration().begin().await.unwrap();
    let capital = Money::from_paise(CAPITAL);
    let provider = h.provider();
    let opened = provider.open_account(tx.new_account(), account, capital);
    let portfolio = opened.await.unwrap();
    tx.commit().await.unwrap();
    (account, portfolio)
}

fn reset_to(portfolio: &Portfolio, capital: i64) -> ResetRequest {
    ResetRequest {
        expected_portfolio_id: portfolio.data().id,
        capital: Money::from_paise(capital),
        closing_quotes: Vec::new(),
    }
}

fn check(portfolio_id: PortfolioId, security_id: SecurityId, cash_change: i64) -> OrderCheck {
    OrderCheck {
        portfolio_id,
        security_id,
        side: Side::Buy,
        quantity: quantity(1),
        cash_change: Money::from_paise(cash_change),
    }
}

pub async fn capabilities_describe_a_paper_account(h: &impl AccountProviderHarness) {
    let Capability::Available(features) = h.provider().capabilities().features else {
        panic!("the provider is unavailable");
    };
    assert_eq!(features.account_kind, AccountKind::Paper);
    assert_eq!(features.currency, Currency::Inr);
    assert_eq!(features.max_active_portfolios, 1);
}

pub async fn opening_stores_a_funded_portfolio_once_committed(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, portfolio) = open(h, &samples).await;
    let data = portfolio.data();
    assert_eq!(data.account_id, account.id);
    assert_eq!(data.initial_capital, Money::from_paise(CAPITAL));
    assert_eq!(data.balances, unused(CAPITAL));
    assert!(portfolio.is_active());

    let mut tx = h.provider().lock_for_management(account.id).await.unwrap();
    let store = tx.store();
    assert_eq!(store.active_portfolio().await, Ok(Some(portfolio)));
    let balance = store.ledger().balance(data.id).await;
    assert_eq!(balance, Ok(Money::from_paise(CAPITAL)));
}

pub async fn a_failed_opening_leaves_nothing(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let capital = Money::from_paise(CAPITAL);
    let provider = h.provider();
    let unknown_user = samples.account();
    let mut tx = h.registration().begin().await.unwrap();
    let opened = provider.open_account(tx.new_account(), unknown_user, capital);
    let missing = AccountError::Repository(RepositoryError::MissingReference);
    assert_eq!(opened.await, Err(missing));
    tx.rollback().await.unwrap();

    // The provider does not commit what the caller abandons.
    let abandoned = samples.account();
    h.prepare_user(abandoned.user_id).await;
    let mut tx = h.registration().begin().await.unwrap();
    let opened = provider.open_account(tx.new_account(), abandoned, capital);
    opened.await.unwrap();
    drop(tx);

    for account in [unknown_user, abandoned] {
        let locked = provider.lock_for_order(account.id).await;
        assert_eq!(locked.err(), Some(AccountError::NotFound));
    }
}

pub async fn a_reset_archives_the_portfolio_and_opens_another(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, old) = open(h, &samples).await;
    let mut tx = h.provider().lock_for_management(account.id).await.unwrap();
    let provider = h.provider();
    let reset = provider.reset_portfolio(tx.store(), reset_to(&old, 2 * CAPITAL));
    let new = reset.await.unwrap();
    tx.commit().await.unwrap();

    assert_ne!(new.data().id, old.data().id);
    assert_eq!(new.data().balances, unused(2 * CAPITAL));
    let mut tx = h.provider().lock_for_management(account.id).await.unwrap();
    let store = tx.store();
    assert_eq!(store.active_portfolio().await, Ok(Some(new)));
    let balance = store.ledger().balance(new.data().id).await;
    assert_eq!(balance, Ok(Money::from_paise(2 * CAPITAL)));
    let archived = store.find_portfolio(old.data().id).await.unwrap().unwrap();
    let status = archived.data().status;
    assert!(matches!(status, PortfolioStatus::Archived { .. }));
    assert_eq!(archived.data().balances, old.data().balances);
    let balance = store.ledger().balance(old.data().id).await;
    assert_eq!(
        balance,
        Ok(Money::from_paise(CAPITAL)),
        "nothing is deleted"
    );
}

pub async fn a_repeated_reset_changes_nothing(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, first) = open(h, &samples).await;
    let provider = h.provider();
    let mut tx = provider.lock_for_management(account.id).await.unwrap();
    let reset = provider.reset_portfolio(tx.store(), reset_to(&first, CAPITAL));
    let second = reset.await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = provider.lock_for_management(account.id).await.unwrap();
    let repeated = provider.reset_portfolio(tx.store(), reset_to(&first, CAPITAL));
    assert_eq!(repeated.await, Err(AccountError::PortfolioNotActive));
    tx.rollback().await.unwrap();
    let stored = stored_portfolio(h, account.id, second.data().id).await;
    assert_eq!(stored, Some(second));
}

pub async fn a_reset_is_not_committed_by_the_provider(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, portfolio) = open(h, &samples).await;
    let provider = h.provider();
    let mut tx = provider.lock_for_management(account.id).await.unwrap();
    let reset = provider.reset_portfolio(tx.store(), reset_to(&portfolio, CAPITAL));
    reset.await.unwrap();
    drop(tx);
    let stored = stored_portfolio(h, account.id, portfolio.data().id).await;
    assert_eq!(stored, Some(portfolio));
}

pub async fn locks_are_exclusive_and_owned_by_the_caller(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, _) = open(h, &samples).await;
    let provider = h.provider();
    let order = provider.lock_for_order(account.id).await.unwrap();
    assert_eq!(order.account_id(), account.id);
    let busy = Some(AccountError::AccountBusy);
    assert_eq!(provider.lock_for_order(account.id).await.err(), busy);
    assert_eq!(provider.lock_for_management(account.id).await.err(), busy);
    drop(order);
    let management = provider.lock_for_management(account.id).await.unwrap();
    assert_eq!(management.account_id(), account.id);
    assert_eq!(provider.lock_for_order(account.id).await.err(), busy);
    drop(management);
    assert!(provider.lock_for_order(account.id).await.is_ok());

    let unknown = samples.account().id;
    let not_found = Some(AccountError::NotFound);
    assert_eq!(provider.lock_for_order(unknown).await.err(), not_found);
    let locked = provider.lock_for_management(unknown).await;
    assert_eq!(locked.err(), not_found);
}

pub async fn a_check_compares_the_locked_cash(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, portfolio) = open(h, &samples).await;
    let id = portfolio.data().id;
    let security_id = samples.id(SecurityId::from_uuid);
    let provider = h.provider();
    let mut tx = provider.lock_for_order(account.id).await.unwrap();
    for (change, expected) in [
        (-CAPITAL, FundsCheck::Sufficient),
        (-CAPITAL - 1, FundsCheck::InsufficientFunds),
    ] {
        let checked = provider.check_order(tx.account(), check(id, security_id, change));
        assert_eq!(checked.await, Ok(expected));
    }
    drop(tx);

    // The transaction decides, not what is committed.
    let mut tx = provider.lock_for_management(account.id).await.unwrap();
    let less = crate::test_support::samples::spend(&portfolio, 1);
    let version = portfolio.data().version;
    let portfolios = tx.store().portfolios();
    portfolios.save(&less, version).await.unwrap();
    let checked = provider.check_order(tx.store(), check(id, security_id, -CAPITAL));
    assert_eq!(checked.await, Ok(FundsCheck::InsufficientFunds));
}

pub async fn a_check_reserves_nothing(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, portfolio) = open(h, &samples).await;
    let id = portfolio.data().id;
    let security_id = samples.id(SecurityId::from_uuid);
    let provider = h.provider();
    let mut tx = provider.lock_for_order(account.id).await.unwrap();
    for _ in 0..2 {
        let checked = provider.check_order(tx.account(), check(id, security_id, -CAPITAL));
        assert_eq!(checked.await, Ok(FundsCheck::Sufficient));
    }
    tx.commit().await.unwrap();
    let stored = stored_portfolio(h, account.id, id).await;
    assert_eq!(stored, Some(portfolio));
}

pub async fn a_check_needs_the_active_portfolio_of_the_account(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, old) = open(h, &samples).await;
    let (_, foreign) = register(h, &samples, CAPITAL).await;
    let provider = h.provider();
    let mut tx = provider.lock_for_management(account.id).await.unwrap();
    let reset = provider.reset_portfolio(tx.store(), reset_to(&old, CAPITAL));
    reset.await.unwrap();
    tx.commit().await.unwrap();

    let security_id = samples.id(SecurityId::from_uuid);
    for (id, expected) in [
        (old.data().id, AccountError::PortfolioNotActive),
        (foreign.data().id, AccountError::NotFound),
        (samples.id(PortfolioId::from_uuid), AccountError::NotFound),
    ] {
        let mut tx = provider.lock_for_order(account.id).await.unwrap();
        let checked = provider.check_order(tx.account(), check(id, security_id, -1));
        assert_eq!(checked.await, Err(expected));
    }
}

pub async fn queries_need_a_portfolio_of_the_account(h: &impl AccountProviderHarness) {
    let samples = Samples::default();
    let (account, portfolio) = open(h, &samples).await;
    let (other, foreign) = register(h, &samples, CAPITAL).await;
    let provider = h.provider();
    let id = portfolio.data().id;
    let balances = provider.get_balances(account.id, id).await;
    assert_eq!(balances, Ok(portfolio.data().balances));

    let not_found = Some(AccountError::NotFound);
    for (account_id, portfolio_id) in [
        (account.id, foreign.data().id),
        (other.id, id),
        (account.id, samples.id(PortfolioId::from_uuid)),
        (samples.account().id, id),
    ] {
        let balances = provider.get_balances(account_id, portfolio_id).await;
        assert_eq!(balances.err(), not_found);
    }
}

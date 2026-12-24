//! The part of the account provider that needs holdings.

use domain::{Money, Side};

use super::AccountProviderHarness;
use crate::ports::{FundsCheck, OrderCheck, ResetRequest, SecurityClosingQuote};
use crate::test_support::contracts::persistence::{TradingHarness, buy, stored_portfolio, trader};
use crate::test_support::samples::{ASK, CHARGES, Samples, closing_quote, quantity};

const CAPITAL: i64 = 1_000_000;

pub async fn a_sale_needs_enough_shares(h: &(impl AccountProviderHarness + TradingHarness)) {
    let samples = Samples::default();
    let holder = trader(h, &samples, CAPITAL).await;
    buy(h, &samples, &holder, 3).await;
    let other = trader(h, &samples, CAPITAL).await;
    let provider = h.provider();
    let mut tx = provider.lock_for_order(holder.account.id).await.unwrap();
    for (security_id, shares, expected) in [
        (holder.security_id, 3, FundsCheck::Sufficient),
        (holder.security_id, 4, FundsCheck::InsufficientHoldings),
        (other.security_id, 1, FundsCheck::InsufficientHoldings),
    ] {
        let check = OrderCheck {
            portfolio_id: holder.portfolio.data().id,
            security_id,
            side: Side::Sell,
            quantity: quantity(shares),
            cash_change: Money::from_paise(1),
        };
        let checked = provider.check_order(tx.account(), check).await;
        assert_eq!(checked, Ok(expected), "{shares} shares");
    }
}

/// Possible if the charges exceed the value of the shares.
pub async fn a_sale_may_not_leave_negative_cash(
    h: &(impl AccountProviderHarness + TradingHarness),
) {
    let samples = Samples::default();
    let holder = trader(h, &samples, ASK + CHARGES).await;
    buy(h, &samples, &holder, 1).await;
    let provider = h.provider();
    let mut tx = provider.lock_for_order(holder.account.id).await.unwrap();
    for (change, expected) in [
        (0, FundsCheck::Sufficient),
        (-1, FundsCheck::InsufficientFunds),
    ] {
        let check = OrderCheck {
            portfolio_id: holder.portfolio.data().id,
            security_id: holder.security_id,
            side: Side::Sell,
            quantity: quantity(1),
            cash_change: Money::from_paise(change),
        };
        let checked = provider.check_order(tx.account(), check).await;
        assert_eq!(checked, Ok(expected));
    }
}

pub async fn a_reset_values_every_open_holding(h: &(impl AccountProviderHarness + TradingHarness)) {
    let samples = Samples::default();
    let holder = trader(h, &samples, CAPITAL).await;
    let bought = buy(h, &samples, &holder, 3).await;
    let account_id = holder.account.id;
    let old = bought.portfolio.data();
    let price = closing_quote(holder.instrument_id);
    let request = ResetRequest {
        expected_portfolio_id: old.id,
        capital: Money::from_paise(CAPITAL),
        closing_quotes: vec![SecurityClosingQuote {
            security_id: holder.security_id,
            quote: price.clone(),
        }],
    };
    let provider = h.provider();
    let mut tx = provider.lock_for_management(account_id).await.unwrap();
    let reset = provider.reset_portfolio(tx.store(), request).await;
    let new = reset.unwrap();
    tx.commit().await.unwrap();

    let kept = provider.get_holdings(account_id, old.id).await.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].data().quantity, quantity(3));
    assert_eq!(kept[0].data().closing_quote, Some(price));
    let balances = provider.get_balances(account_id, old.id).await;
    assert_eq!(balances, Ok(old.balances));
    let holdings = provider.get_holdings(account_id, new.data().id).await;
    assert_eq!(holdings, Ok(Vec::new()));
}

pub async fn a_reset_without_every_price_is_refused(
    h: &(impl AccountProviderHarness + TradingHarness),
) {
    let samples = Samples::default();
    let holder = trader(h, &samples, CAPITAL).await;
    let bought = buy(h, &samples, &holder, 3).await;
    let id = bought.portfolio.data().id;
    let provider = h.provider();
    let locked = provider.lock_for_management(holder.account.id).await;
    let mut tx = locked.unwrap();
    let request = ResetRequest {
        expected_portfolio_id: id,
        capital: Money::from_paise(CAPITAL),
        closing_quotes: Vec::new(),
    };
    let reset = provider.reset_portfolio(tx.store(), request).await;
    assert!(reset.is_err());
    tx.rollback().await.unwrap();
    let stored = stored_portfolio(h, holder.account.id, id).await;
    assert_eq!(stored, Some(bought.portfolio));
}

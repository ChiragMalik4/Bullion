//! Orders, trades, holdings and settlement as a whole.

use std::sync::Arc;

use domain::{InstrumentId, SecurityId, Side, TimeRange, Trade, TradeData};
use tokio::task::JoinSet;

use super::{
    MISSING, NOT_FOUND, NOT_WRITABLE, PURCHASE_STEPS, TradingHarness, WRONG_ACCOUNT, assert_stored,
    begin_order, buy, manage, purchase_step, refused, replace_portfolio, stored_portfolio, trader,
    write_purchase,
};
use crate::ports::{CommitError, SecurityClosingQuote, StoredOrder};
use crate::settlement::contract::open;
use crate::test_support::samples::{ASK, CHARGES, Samples, Trader, at, closing_quote};

const CAPITAL: i64 = 1_000_000;

pub async fn a_commit_stores_every_record_of_a_purchase(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let purchase = buy(h, &samples, &trader, 3).await;
    assert_stored(h, &purchase, true).await;
}

/// Ends the transaction after each step in turn, in every way that is not a commit.
pub async fn a_purchase_stopped_at_any_step_leaves_nothing(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let purchase = samples.purchase(&trader, &trader.portfolio, None, 3);
    for steps in 1..=PURCHASE_STEPS {
        for drop_it in [true, false] {
            let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
            for step in 0..steps {
                let written = purchase_step(&mut *tx, &purchase, step).await;
                written.unwrap();
            }
            if drop_it {
                drop(tx);
            } else {
                tx.rollback().await.unwrap();
            }
            assert_stored(h, &purchase, false).await;
        }
    }
}

/// Repeats each step of a purchase that a transaction may make only once, ignores the
/// refusal, and tries to commit.
pub async fn every_failed_order_operation_prevents_the_commit(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    for repeated in 0..PURCHASE_STEPS {
        // Saving a holding again is allowed.
        if repeated == 3 {
            continue;
        }
        let purchase = samples.purchase(&trader, &trader.portfolio, None, 3);
        let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
        write_purchase(&mut *tx, &purchase).await;
        let failed = purchase_step(&mut *tx, &purchase, repeated).await;
        assert!(failed.is_err(), "step {repeated}");
        let commit = tx.commit().await;
        assert_eq!(commit, Err(CommitError::RolledBack), "step {repeated}");
        assert_stored(h, &purchase, false).await;
    }
}

pub async fn a_rejected_order_is_stored_without_a_trade(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let (order, received) = samples.order(&trader, Side::Buy, 3);
    let (rejected, event) = samples.rejected(&order);
    let details = samples.details();

    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let orders = tx.orders();
    orders.insert(&order, &received, &details).await.unwrap();
    orders.record_transition(&rejected, &event).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let key = order.client_order_id();
    let stored = tx.orders().find_by_client_order_id(key).await;
    let expected = StoredOrder {
        order: rejected,
        details,
    };
    assert_eq!(stored, Ok(Some(expected)));
    let trade = tx.trade_history().find_by_order(order.id()).await;
    assert_eq!(trade, Ok(None));
    let active = tx.account().active_portfolio().await;
    assert_eq!(active, Ok(Some(trader.portfolio)));
    let history = h.order_history(order.id()).await;
    let expected = [received, event].map(|e| (e.from(), e.to()));
    assert_eq!(history, expected);
}

pub async fn a_finished_order_never_changes(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let account_id = trader.account.id;
    let purchase = buy(h, &samples, &trader, 3).await;
    let (rejected, event) = samples.rejected(&purchase.received);
    refused!(h, account_id, tx => tx.orders().record_transition(&rejected, &event), NOT_WRITABLE);
    assert_stored(h, &purchase, true).await;

    let (unknown, _) = samples.order(&trader, Side::Buy, 1);
    let (unknown, event) = samples.rejected(&unknown);
    refused!(h, account_id, tx => tx.orders().record_transition(&unknown, &event), NOT_FOUND);
}

pub async fn an_order_needs_its_portfolio_and_listing(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let mut no_portfolio = trader.clone();
    no_portfolio.portfolio = samples.portfolio(trader.account.id, CAPITAL);
    let mut no_listing = trader.clone();
    no_listing.instrument_id = samples.id(InstrumentId::from_uuid);
    let details = samples.details();
    for invalid in [no_portfolio, no_listing] {
        let (order, event) = samples.order(&invalid, Side::Buy, 1);
        let id = trader.account.id;
        refused!(h, id, tx => tx.orders().insert(&order, &event, &details), MISSING);
    }
}

pub async fn a_trade_fits_its_order_and_listing(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let other_instrument = samples.id(InstrumentId::from_uuid);
    let other_security = samples.id(SecurityId::from_uuid);
    h.prepare_listing(other_instrument, other_security).await;
    let (order, event) = samples.order(&trader, Side::Buy, 1);
    let details = samples.details();
    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let orders = tx.orders();
    orders.insert(&order, &event, &details).await.unwrap();
    tx.commit().await.unwrap();

    let trade = samples.trade(&trader, &order, at(2));
    let (unknown_order, _) = samples.order(&trader, Side::Buy, 1);
    let mut elsewhere = trader.clone();
    elsewhere.instrument_id = other_instrument;
    elsewhere.security_id = other_security;
    let key = order.client_order_id();
    let (other_listing, _) = samples.order_with_key(&elsewhere, Side::Buy, 1, key);
    let changed = |change: &dyn Fn(&mut TradeData)| {
        let mut data = trade.data().clone();
        change(&mut data);
        Trade::new(data).unwrap()
    };
    let without_order = samples.trade(&trader, &unknown_order, at(2));
    let wrong_security = changed(&|data| data.security_id = other_security);
    let mut wrong_listing = samples
        .trade(&elsewhere, &other_listing, at(2))
        .data()
        .clone();
    wrong_listing.order_id = order.id();
    let wrong_listing = Trade::new(wrong_listing).unwrap();
    for invalid in [without_order, wrong_security, wrong_listing] {
        let id = trader.account.id;
        refused!(h, id, tx => open(tx.settlement()).trades().insert(&invalid), MISSING);
    }
    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let inserted = open(tx.settlement()).trades().insert(&trade).await;
    assert_eq!(inserted, Ok(()), "the original is valid");
}

pub async fn a_ledger_entry_needs_its_trade(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let purchase = samples.purchase(&trader, &trader.portfolio, None, 1);
    let id = trader.account.id;
    let entries = &purchase.entries;
    refused!(h, id, tx => open(tx.settlement()).ledger().append(entries), MISSING);
}

pub async fn sales_are_found_by_portfolio_security_and_time(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let portfolio_id = trader.portfolio.data().id;
    let other_exchange = samples.id(InstrumentId::from_uuid);
    h.prepare_listing(other_exchange, trader.security_id).await;
    let mut elsewhere = trader.clone();
    elsewhere.instrument_id = other_exchange;

    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    for (seller, side, seconds) in [(&trader, Side::Buy, 10), (&elsewhere, Side::Sell, 20)] {
        let (order, event) = samples.order(seller, side, 1);
        let details = samples.details();
        let inserted = tx.orders().insert(&order, &event, &details).await;
        inserted.unwrap();
        let trade = samples.trade(seller, &order, at(seconds));
        let inserted = open(tx.settlement()).trades().insert(&trade).await;
        inserted.unwrap();
        let found = tx.trade_history().find_by_order(order.id()).await;
        assert_eq!(found, Ok(Some(trade)));
    }
    tx.commit().await.unwrap();

    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let trades = tx.trade_history();
    // The start belongs to the period and the end does not. A purchase does not count,
    // and neither does the exchange.
    for (from, to, expected) in [
        (0, 30, true),
        (20, 21, true),
        (0, 20, false),
        (21, 30, false),
        (5, 15, false),
    ] {
        let period = TimeRange::new(at(from), at(to)).unwrap();
        let found = trades
            .has_sale_between(portfolio_id, trader.security_id, period)
            .await;
        assert_eq!(found, Ok(expected), "from {from} to {to}");
    }
    let day = TimeRange::new(at(0), at(30)).unwrap();
    let other = samples.id(SecurityId::from_uuid);
    let found = trades.has_sale_between(portfolio_id, other, day).await;
    assert_eq!(found, Ok(false));
    drop(tx);

    // A new portfolio starts without sales.
    let next = replace_portfolio(h, &samples, &trader.portfolio).await;
    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    let found = tx
        .trade_history()
        .has_sale_between(next.data().id, trader.security_id, day)
        .await;
    assert_eq!(found, Ok(false));
}

pub async fn a_sold_holding_is_kept_but_not_open(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let portfolio_id = trader.portfolio.data().id;
    let bought = buy(h, &samples, &trader, 3).await.holding;
    let sold = samples.holding(&trader, 0);
    for (holding, open) in [(&bought, true), (&sold, false)] {
        let mut tx = manage(&*h.persistence(), trader.account.id).await;
        tx.store().holdings().save(holding).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
        let account = tx.account();
        let found = account.find_holding(portfolio_id, trader.security_id);
        assert_eq!(found.await, Ok(Some(holding.clone())));
        let expected: Vec<_> = open.then(|| holding.clone()).into_iter().collect();
        assert_eq!(account.open_holdings(portfolio_id).await, Ok(expected));
        drop(tx);
        let persistence = h.persistence();
        let all = persistence.read_holdings(trader.account.id, portfolio_id);
        assert_eq!(all.await, Ok(vec![holding.clone()]));
    }

    let mut unknown = trader.clone();
    unknown.security_id = samples.id(SecurityId::from_uuid);
    let holding = samples.holding(&unknown, 1);
    let id = trader.account.id;
    refused!(h, id, tx => open(tx.settlement()).holdings().save(&holding), MISSING);
}

pub async fn a_closing_price_is_set_once_and_only_if_shares_are_held(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let id = trader.account.id;
    let portfolio_id = trader.portfolio.data().id;
    let quotes = [SecurityClosingQuote {
        security_id: trader.security_id,
        quote: closing_quote(trader.instrument_id),
    }];
    let quotes = quotes.as_slice();
    let set = |expected| async move {
        let mut tx = manage(&*h.persistence(), id).await;
        let holdings = tx.store().holdings();
        let set = holdings.record_closing_quotes(portfolio_id, quotes).await;
        assert_eq!(set, expected);
        let commit = tx.commit().await;
        assert_eq!(commit, expected.map_err(|_| CommitError::RolledBack));
    };
    set(NOT_FOUND).await;
    let bought = buy(h, &samples, &trader, 3).await;
    set(Ok(())).await;
    let stored = h.persistence().read_holdings(id, portfolio_id).await;
    let stored = stored.unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].data().closing_quote,
        Some(quotes[0].quote.clone())
    );
    assert_eq!(stored[0].data().quantity, bought.holding.data().quantity);
    set(NOT_WRITABLE).await;

    let mut tx = manage(&*h.persistence(), id).await;
    let sold = samples.holding(&trader, 0);
    tx.store().holdings().save(&sold).await.unwrap();
    tx.commit().await.unwrap();
    set(NOT_FOUND).await;
}

pub async fn nothing_in_an_archived_portfolio_changes(h: &impl TradingHarness) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let id = trader.account.id;
    let portfolio_id = trader.portfolio.data().id;
    // An unfinished order, which must not become writable through its open state.
    let (order, event) = samples.order(&trader, Side::Buy, 1);
    let details = samples.details();
    let mut tx = begin_order(&*h.persistence(), id).await;
    let orders = tx.orders();
    orders.insert(&order, &event, &details).await.unwrap();
    let holding = samples.holding(&trader, 3);
    let store = open(tx.settlement());
    store.holdings().save(&holding).await.unwrap();
    tx.commit().await.unwrap();
    replace_portfolio(h, &samples, &trader.portfolio).await;

    let (new, new_event) = samples.order(&trader, Side::Buy, 1);
    refused!(h, id, tx => tx.orders().insert(&new, &new_event, &details), NOT_WRITABLE);
    let (rejected, event) = samples.rejected(&order);
    refused!(h, id, tx => tx.orders().record_transition(&rejected, &event), NOT_WRITABLE);
    let trade = samples.trade(&trader, &order, at(2));
    refused!(h, id, tx => open(tx.settlement()).trades().insert(&trade), NOT_WRITABLE);
    refused!(h, id, tx => open(tx.settlement()).holdings().save(&holding), NOT_WRITABLE);
    let quotes = [SecurityClosingQuote {
        security_id: trader.security_id,
        quote: closing_quote(trader.instrument_id),
    }];
    refused!(
        h,
        id,
        tx => open(tx.settlement()).holdings().record_closing_quotes(portfolio_id, &quotes),
        NOT_WRITABLE
    );
    let stored = h.persistence().read_holdings(id, portfolio_id).await;
    assert_eq!(stored, Ok(vec![holding]), "it stays readable");
}

pub async fn other_accounts_records_are_invisible_and_not_writable(h: &impl TradingHarness) {
    let samples = Samples::default();
    let mine = trader(h, &samples, CAPITAL).await;
    let id = mine.account.id;
    let other = trader(h, &samples, CAPITAL).await;
    let theirs = buy(h, &samples, &other, 3).await;
    let their_portfolio = other.portfolio.data().id;

    let mut tx = begin_order(&*h.persistence(), id).await;
    let key = theirs.received.client_order_id();
    let found = tx.orders().find_by_client_order_id(key).await;
    assert_eq!(found, Ok(None));
    let trades = tx.trade_history();
    assert_eq!(trades.find_by_order(theirs.received.id()).await, Ok(None));
    let account = tx.account();
    let found = account.find_holding(their_portfolio, other.security_id);
    assert_eq!(found.await, Ok(None));
    assert_eq!(account.open_holdings(their_portfolio).await, Ok(vec![]));
    drop(tx);

    let mut sale = begin_order(&*h.persistence(), other.account.id).await;
    let (order, event) = samples.order(&other, Side::Sell, 1);
    let details = samples.details();
    let orders = sale.orders();
    orders.insert(&order, &event, &details).await.unwrap();
    let trade = samples.trade(&other, &order, at(20));
    let trades = open(sale.settlement());
    trades.trades().insert(&trade).await.unwrap();
    sale.commit().await.unwrap();
    let mut tx = begin_order(&*h.persistence(), id).await;
    let day = TimeRange::new(at(0), at(30)).unwrap();
    let trades = tx.trade_history();
    let found = trades.has_sale_between(their_portfolio, other.security_id, day);
    assert_eq!(found.await, Ok(false));
    drop(tx);

    let (new, new_event) = samples.order(&other, Side::Buy, 1);
    refused!(h, id, tx => tx.orders().insert(&new, &new_event, &details), WRONG_ACCOUNT);
    // The portfolio alone does not decide: this order names the other account.
    let mixed = Trader {
        account: other.account,
        ..mine
    };
    let (new, new_event) = samples.order(&mixed, Side::Buy, 1);
    refused!(h, id, tx => tx.orders().insert(&new, &new_event, &details), WRONG_ACCOUNT);
    let (rejected, event) = samples.rejected(&order);
    refused!(h, id, tx => tx.orders().record_transition(&rejected, &event), WRONG_ACCOUNT);
    let trade = samples.trade(&other, &theirs.received, at(3));
    refused!(h, id, tx => open(tx.settlement()).trades().insert(&trade), WRONG_ACCOUNT);
    let holding = &theirs.holding;
    refused!(h, id, tx => open(tx.settlement()).holdings().save(holding), WRONG_ACCOUNT);
    let quotes = [SecurityClosingQuote {
        security_id: other.security_id,
        quote: closing_quote(other.instrument_id),
    }];
    refused!(
        h,
        id,
        tx => open(tx.settlement()).holdings().record_closing_quotes(their_portfolio, &quotes),
        WRONG_ACCOUNT
    );
    let entries = &theirs.entries;
    refused!(h, id, tx => open(tx.settlement()).ledger().append(entries), WRONG_ACCOUNT);
    let stored = stored_portfolio(h, other.account.id, their_portfolio).await;
    assert_eq!(stored, Some(theirs.portfolio));
}

/// Complete purchases, of which the cash suffices for five.
pub async fn parallel_purchases_never_overdraw(h: &impl TradingHarness) {
    let samples = Arc::new(Samples::default());
    let cost = ASK + CHARGES;
    let trader = trader(h, &samples, 5 * cost).await;
    let portfolio_id = trader.portfolio.data().id;
    let mut tasks = JoinSet::new();
    for _ in 0..30 {
        let (persistence, samples, trader) = (h.persistence(), samples.clone(), trader.clone());
        tasks.spawn(async move {
            let mut tx = begin_order(&*persistence, trader.account.id).await;
            let account = tx.account();
            let current = account.active_portfolio().await.unwrap().unwrap();
            let held = account.find_holding(portfolio_id, trader.security_id);
            let held = held.await.unwrap();
            tokio::task::yield_now().await;
            if current.data().balances.cash.paise() < cost {
                tx.rollback().await.unwrap();
                return 0;
            }
            let purchase = samples.purchase(&trader, &current, held.as_ref(), 1);
            write_purchase(&mut *tx, &purchase).await;
            tx.commit().await.unwrap();
            1
        });
    }
    let successful: i64 = tasks.join_all().await.into_iter().sum();
    assert_eq!(successful, 5);
    let mut tx = manage(&*h.persistence(), trader.account.id).await;
    let store = tx.store();
    let stored = store.active_portfolio().await.unwrap().unwrap();
    assert_eq!(stored.data().balances.cash.paise(), 0);
    let balance = store.ledger().balance(portfolio_id).await.unwrap();
    assert_eq!(balance.paise(), 0);
    let held = store.open_holdings(portfolio_id).await.unwrap();
    assert_eq!(held[0].data().quantity.shares(), 5);
}

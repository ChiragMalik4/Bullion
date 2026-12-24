//! Repeated requests that use the same idempotency key.

use std::sync::Arc;

use domain::{ClientOrderId, Side};
use tokio::task::JoinSet;
use tokio::time::sleep;

use super::{
    DUPLICATE, TradingHarness, begin_order, buy, refused, replace_portfolio, trader, write_purchase,
};
use crate::ports::StoredOrder;
use crate::test_support::samples::Samples;

const CAPITAL: i64 = 1_000_000;

/// What a second request with the same key finds after waiting for the first, which
/// looked before either had stored anything.
async fn found_after_waiting(h: &impl TradingHarness, commit: bool) {
    let samples = Samples::default();
    let trader = trader(h, &samples, CAPITAL).await;
    let account_id = trader.account.id;
    let purchase = samples.purchase(&trader, &trader.portfolio, None, 1);
    let key = purchase.received.client_order_id();
    let mut first = begin_order(&*h.persistence(), account_id).await;
    let persistence = h.persistence();
    let second = tokio::spawn(async move {
        let mut tx = persistence.begin_for_order(account_id).await.unwrap();
        tx.orders().find_by_client_order_id(key).await.unwrap()
    });
    sleep(h.lock_limit() / 4).await;
    assert!(!second.is_finished(), "the lock was not exclusive");
    write_purchase(&mut *first, &purchase).await;
    if commit {
        first.commit().await.unwrap();
    } else {
        first.rollback().await.unwrap();
    }
    let expected = commit.then_some(StoredOrder {
        order: purchase.filled,
        details: purchase.details,
    });
    assert_eq!(second.await.unwrap(), expected);
}

pub async fn a_waiting_duplicate_finds_the_committed_order(h: &impl TradingHarness) {
    found_after_waiting(h, true).await;
}

pub async fn a_waiting_duplicate_finds_nothing_after_a_rollback(h: &impl TradingHarness) {
    found_after_waiting(h, false).await;
}

pub async fn parallel_duplicates_store_one_order(h: &impl TradingHarness) {
    let samples = Arc::new(Samples::default());
    let trader = trader(h, &samples, CAPITAL).await;
    let key = samples.id(ClientOrderId::from_uuid);
    let mut tasks = JoinSet::new();
    for _ in 0..20 {
        let (persistence, samples, trader) = (h.persistence(), samples.clone(), trader.clone());
        tasks.spawn(async move {
            let mut tx = begin_order(&*persistence, trader.account.id).await;
            let found = tx.orders().find_by_client_order_id(key).await.unwrap();
            tokio::task::yield_now().await;
            if let Some(stored) = found {
                return (stored.order.id(), false);
            }
            let (order, event) = samples.order_with_key(&trader, Side::Buy, 1, key);
            let details = samples.details();
            let orders = tx.orders();
            orders.insert(&order, &event, &details).await.unwrap();
            tx.commit().await.unwrap();
            (order.id(), true)
        });
    }
    let results = tasks.join_all().await;
    assert_eq!(results.iter().filter(|(_, new)| *new).count(), 1);
    let first = results[0].0;
    assert!(results.iter().all(|(id, _)| *id == first));
}

pub async fn a_key_is_used_once_per_account(h: &impl TradingHarness) {
    let samples = Samples::default();
    let first = trader(h, &samples, CAPITAL).await;
    let key = buy(h, &samples, &first, 1).await.received.client_order_id();
    let (order, event) = samples.order_with_key(&first, Side::Buy, 2, key);
    let details = samples.details();
    let id = first.account.id;
    refused!(h, id, tx => tx.orders().insert(&order, &event, &details), DUPLICATE);

    let second = trader(h, &samples, CAPITAL).await;
    let (order, event) = samples.order_with_key(&second, Side::Buy, 1, key);
    let mut tx = begin_order(&*h.persistence(), second.account.id).await;
    let inserted = tx.orders().insert(&order, &event, &details).await;
    assert_eq!(inserted, Ok(()), "another account may use the same key");
    tx.commit().await.unwrap();
}

pub async fn a_key_is_remembered_after_a_reset(h: &impl TradingHarness) {
    let samples = Samples::default();
    let mut trader = trader(h, &samples, CAPITAL).await;
    let id = trader.account.id;
    let bought = buy(h, &samples, &trader, 1).await;
    let key = bought.received.client_order_id();
    trader.portfolio = replace_portfolio(h, &samples, &bought.portfolio).await;

    let mut tx = begin_order(&*h.persistence(), id).await;
    let found = tx.orders().find_by_client_order_id(key).await.unwrap();
    assert_eq!(found.unwrap().order, bought.filled);
    drop(tx);
    let (order, event) = samples.order_with_key(&trader, Side::Buy, 1, key);
    let details = samples.details();
    refused!(h, id, tx => tx.orders().insert(&order, &event, &details), DUPLICATE);
}

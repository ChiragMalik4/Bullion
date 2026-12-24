use domain::{InstrumentId, Order, Quote, RejectionCode, SecurityId, Side};

use super::{ExecutionHarness, FailingExecutionHarness};
use crate::Capability;
use crate::ports::{ExecutionContext, ExecutionError, ExecutionOutcome, OrderIntent};
use crate::test_support::samples::{Samples, Trader, at, quote, quote_with};

fn order(side: Side, shares: i64) -> Order {
    let samples = Samples::default();
    let account = samples.account();
    let trader = Trader {
        account,
        portfolio: samples.portfolio(account.id, 1),
        instrument_id: samples.id(InstrumentId::from_uuid),
        security_id: samples.id(SecurityId::from_uuid),
    };
    samples.order(&trader, side, shares).0
}

async fn execute(
    h: &impl ExecutionHarness,
    order: &Order,
    quote: Quote,
) -> Result<ExecutionOutcome, ExecutionError> {
    let context = ExecutionContext { quote, at: at(77) };
    let provider = h.provider();
    provider.execute(OrderIntent::from(order), context).await
}

/// Which of the prices of the quote applies is not decided yet (OQ-022), so any of them
/// is accepted.
pub async fn a_fill_covers_the_order_at_the_supplied_quote_and_time(h: &impl ExecutionHarness) {
    let Capability::Available(_) = h.provider().capabilities().features else {
        panic!("the provider is unavailable");
    };
    for side in [Side::Buy, Side::Sell] {
        for shift in [0, 700] {
            let order = order(side, 7);
            let quote = quote_with(order.instrument_id(), shift, true, true);
            let prices = *quote.prices();
            let filled = execute(h, &order, quote).await;
            let Ok(ExecutionOutcome::Filled(fill)) = filled else {
                panic!("not filled: {filled:?}");
            };
            assert_eq!(fill.quantity(), order.quantity());
            assert_eq!(fill.executed_at(), at(77));
            let quoted = [prices.best_bid, prices.best_ask];
            let mut quoted = quoted.iter().flatten().map(|level| level.price);
            let supplied = fill.price() == prices.ltp || quoted.any(|p| p == fill.price());
            assert!(supplied, "the price is not from the supplied quote");
        }
    }
}

pub async fn a_quote_without_bid_and_ask_is_a_rejection(h: &impl ExecutionHarness) {
    for side in [Side::Buy, Side::Sell] {
        let order = order(side, 7);
        let quote = quote_with(order.instrument_id(), 0, false, false);
        let expected = ExecutionOutcome::Rejected(RejectionCode::QuoteUnavailable);
        assert_eq!(execute(h, &order, quote).await, Ok(expected));
    }
}

/// The caller must not be told more than is known, whether or not the order was executed.
pub async fn a_lost_answer_is_never_reported_as_a_result(h: &impl FailingExecutionHarness) {
    let order = order(Side::Buy, 7);
    for executed in [true, false] {
        let before = h.executed_orders().await;
        h.lose_next_answer(executed).await;
        let result = execute(h, &order, quote(order.instrument_id())).await;
        assert!(
            matches!(result, Err(ExecutionError::OutcomeUnknown(_))),
            "{result:?}"
        );
        let after = h.executed_orders().await;
        assert_eq!(after - before, usize::from(executed), "it was repeated");
    }
}

pub async fn a_definite_failure_is_reported_as_not_executed(h: &impl FailingExecutionHarness) {
    let order = order(Side::Buy, 7);
    h.refuse_next_order().await;
    let result = execute(h, &order, quote(order.instrument_id())).await;
    assert!(
        matches!(result, Err(ExecutionError::NotExecuted(_))),
        "{result:?}"
    );
    assert_eq!(h.executed_orders().await, 0);
}

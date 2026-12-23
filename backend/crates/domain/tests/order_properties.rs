//! Properties of the order state machine for any sequence of operations.

use domain::{
    AccountId, ClientOrderId, DomainError, InstrumentId, NewOrder, Order, OrderEventId, OrderId,
    OrderStatus, OrderType, PortfolioId, Price, ProductType, Quantity, RejectionCode, Side,
};
use proptest::prelude::*;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
enum Operation {
    Reject(RejectionCode),
    Fill { paise: i64, shares: i64 },
}

fn code() -> impl Strategy<Value = RejectionCode> {
    prop::sample::select(vec![
        RejectionCode::MarketClosed,
        RejectionCode::InstrumentNotTradable,
        RejectionCode::InvalidQuantity,
        RejectionCode::QuoteUnavailable,
        RejectionCode::QuoteStale,
        RejectionCode::InsufficientFunds,
        RejectionCode::InsufficientHoldings,
        RejectionCode::ExecutionProviderError,
    ])
}

/// Few share counts, so that fills with the right quantity are common.
fn operation() -> impl Strategy<Value = Operation> {
    prop_oneof![
        1 => code().prop_map(Operation::Reject),
        3 => (1..=i64::MAX, 1..=3_i64)
            .prop_map(|(paise, shares)| Operation::Fill { paise, shares }),
    ]
}

proptest! {
    #[test]
    fn at_most_one_operation_succeeds_and_a_final_order_never_changes(
        ordered in 1..=3_i64,
        operations in prop::collection::vec((operation(), -100..=100_i64), 0..12),
    ) {
        let start = OffsetDateTime::UNIX_EPOCH;
        let id = OrderId::from_uuid(Uuid::from_u128(1));
        let new = NewOrder {
            id,
            account_id: AccountId::from_uuid(Uuid::from_u128(2)),
            portfolio_id: PortfolioId::from_uuid(Uuid::from_u128(3)),
            instrument_id: InstrumentId::from_uuid(Uuid::from_u128(4)),
            client_order_id: ClientOrderId::from_uuid(Uuid::from_u128(5)),
            side: Side::Buy,
            order_type: OrderType::Market,
            product_type: ProductType::Delivery,
            quantity: Quantity::new(ordered).unwrap(),
        };
        let first_event = OrderEventId::from_uuid(Uuid::from_u128(1_000));
        let (mut order, received) = Order::receive(new, first_event, start).unwrap();
        let mut events = vec![received];

        for (number, (operation, seconds)) in (1_001_u128..).zip(operations) {
            let before = order.clone();
            let event_id = OrderEventId::from_uuid(Uuid::from_u128(number));
            let at = start + Duration::seconds(seconds);
            let result = match operation {
                Operation::Reject(code) => order.reject(code, event_id, at),
                Operation::Fill { paise, shares } => order.fill(
                    Price::from_paise(paise).unwrap(),
                    Quantity::new(shares).unwrap(),
                    event_id,
                    at,
                ),
            };
            match result {
                Ok(event) => {
                    // Only an unfinished order can change, and the event describes it.
                    prop_assert_eq!(before.status(), OrderStatus::Received);
                    prop_assert_eq!(event.from(), Some(before.status()));
                    prop_assert_eq!(event.to(), order.status());
                    prop_assert_eq!(event.rejection_code(), order.rejection_code());
                    prop_assert_eq!(event.id(), event_id);
                    prop_assert_eq!(event.order_id(), id);
                    prop_assert_eq!(event.created_at(), at);
                    prop_assert_eq!(order.updated_at(), at);
                    prop_assert_eq!(order.created_at(), start);
                    events.push(event);
                }
                Err(error) => {
                    prop_assert_eq!(&order, &before);
                    let refused_as_final =
                        matches!(error, DomainError::IllegalStateTransition { .. });
                    prop_assert_eq!(refused_as_final, before.status() != OrderStatus::Received);
                }
            }
        }

        prop_assert!(events.len() <= 2);
        prop_assert_eq!(events.last().map(|event| event.to()), Some(order.status()));
    }
}

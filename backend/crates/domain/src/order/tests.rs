use time::Duration;
use uuid::Uuid;

use super::*;

const T0: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
const T1: OffsetDateTime = T0.saturating_add(Duration::seconds(5));
const T2: OffsetDateTime = T0.saturating_add(Duration::seconds(9));

const RECEIVED_EVENT: OrderEventId = OrderEventId::from_uuid(Uuid::from_u128(100));
const SECOND_EVENT: OrderEventId = OrderEventId::from_uuid(Uuid::from_u128(101));
const THIRD_EVENT: OrderEventId = OrderEventId::from_uuid(Uuid::from_u128(102));

const ALL_CODES: [RejectionCode; 8] = [
    RejectionCode::MarketClosed,
    RejectionCode::InstrumentNotTradable,
    RejectionCode::InvalidQuantity,
    RejectionCode::QuoteUnavailable,
    RejectionCode::QuoteStale,
    RejectionCode::InsufficientFunds,
    RejectionCode::InsufficientHoldings,
    RejectionCode::ExecutionProviderError,
];

fn shares(n: i64) -> Quantity {
    Quantity::new(n).unwrap()
}

fn price(paise: i64) -> Price {
    Price::from_paise(paise).unwrap()
}

fn new_order(side: Side, quantity: Quantity) -> NewOrder {
    NewOrder {
        id: OrderId::from_uuid(Uuid::from_u128(1)),
        account_id: AccountId::from_uuid(Uuid::from_u128(2)),
        portfolio_id: PortfolioId::from_uuid(Uuid::from_u128(3)),
        instrument_id: InstrumentId::from_uuid(Uuid::from_u128(4)),
        client_order_id: ClientOrderId::from_uuid(Uuid::from_u128(5)),
        side,
        order_type: OrderType::Market,
        product_type: ProductType::Delivery,
        quantity,
    }
}

fn received(quantity: i64) -> Order {
    let new = new_order(Side::Buy, shares(quantity));
    Order::receive(new, RECEIVED_EVENT, T0).unwrap().0
}

fn rejected() -> Order {
    let mut order = received(10);
    let _event = order
        .reject(RejectionCode::MarketClosed, SECOND_EVENT, T1)
        .unwrap();
    order
}

fn filled() -> Order {
    let mut order = received(10);
    let _event = order
        .fill(price(100), shares(10), SECOND_EVENT, T1)
        .unwrap();
    order
}

#[test]
fn a_new_order_is_received_and_keeps_every_field() {
    for side in [Side::Buy, Side::Sell] {
        let new = new_order(side, shares(10));
        let (order, event) = Order::receive(new, RECEIVED_EVENT, T0).unwrap();

        assert_eq!(order.id(), new.id);
        assert_eq!(order.account_id(), new.account_id);
        assert_eq!(order.portfolio_id(), new.portfolio_id);
        assert_eq!(order.instrument_id(), new.instrument_id);
        assert_eq!(order.client_order_id(), new.client_order_id);
        assert_eq!(order.side(), side);
        assert_eq!(order.order_type(), OrderType::Market);
        assert_eq!(order.product_type(), ProductType::Delivery);
        assert_eq!(order.quantity(), shares(10));

        assert_eq!(order.state(), OrderState::Received);
        assert_eq!(order.status(), OrderStatus::Received);
        assert_eq!(order.filled_quantity(), Quantity::ZERO);
        assert_eq!(order.filled_value(), Money::ZERO);
        assert_eq!(order.rejection_code(), None);
        assert_eq!((order.created_at(), order.updated_at()), (T0, T0));

        assert_eq!(event.id(), RECEIVED_EVENT);
        assert_eq!(event.order_id(), new.id);
        assert_eq!(event.kind(), OrderEventKind::Received);
        assert_eq!((event.from(), event.to()), (None, OrderStatus::Received));
        assert_eq!(event.rejection_code(), None);
        assert_eq!(event.created_at(), T0);
    }
}

#[test]
fn an_order_for_zero_shares_is_never_created() {
    let new = new_order(Side::Buy, Quantity::ZERO);
    assert_eq!(
        Order::receive(new, RECEIVED_EVENT, T0),
        Err(DomainError::ZeroOrderQuantity)
    );
}

#[test]
fn a_received_order_can_be_rejected_with_every_code() {
    for code in ALL_CODES {
        let mut order = received(10);
        let event = order.reject(code, SECOND_EVENT, T1).unwrap();

        assert_eq!(order.state(), OrderState::Rejected { code });
        assert_eq!(order.status(), OrderStatus::Rejected);
        assert_eq!(order.rejection_code(), Some(code));
        assert_eq!(order.filled_quantity(), Quantity::ZERO);
        assert_eq!(order.filled_value(), Money::ZERO);
        assert_eq!((order.created_at(), order.updated_at()), (T0, T1));

        assert_eq!(event.id(), SECOND_EVENT);
        assert_eq!(event.order_id(), order.id());
        assert_eq!(event.kind(), OrderEventKind::Rejected { code });
        assert_eq!(event.from(), Some(OrderStatus::Received));
        assert_eq!(event.to(), OrderStatus::Rejected);
        assert_eq!(event.rejection_code(), Some(code));
        assert_eq!(event.created_at(), T1);
    }
}

#[test]
fn a_received_order_can_be_filled_on_either_side() {
    for side in [Side::Buy, Side::Sell] {
        let new = new_order(side, shares(10));
        let (mut order, _event) = Order::receive(new, RECEIVED_EVENT, T0).unwrap();
        let event = order
            .fill(price(245_005), shares(10), SECOND_EVENT, T1)
            .unwrap();

        let value = Money::from_paise(2_450_050);
        assert_eq!(order.state(), OrderState::Filled { value });
        assert_eq!(order.status(), OrderStatus::Filled);
        assert_eq!(order.filled_quantity(), shares(10));
        assert_eq!(order.filled_value(), value);
        assert_eq!(order.rejection_code(), None);
        assert_eq!((order.created_at(), order.updated_at()), (T0, T1));

        assert_eq!(event.id(), SECOND_EVENT);
        assert_eq!(event.order_id(), order.id());
        assert_eq!(event.kind(), OrderEventKind::Filled);
        assert_eq!(event.from(), Some(OrderStatus::Received));
        assert_eq!(event.to(), OrderStatus::Filled);
        assert_eq!(event.rejection_code(), None);
        assert_eq!(event.created_at(), T1);
    }
}

#[test]
fn a_final_order_cannot_be_rejected() {
    for (order, from) in [
        (rejected(), OrderStatus::Rejected),
        (filled(), OrderStatus::Filled),
    ] {
        // Every code, including the one the order may already have.
        for code in ALL_CODES {
            let mut changed = order.clone();
            assert_eq!(
                changed.reject(code, THIRD_EVENT, T2),
                Err(DomainError::IllegalStateTransition {
                    from,
                    to: OrderStatus::Rejected
                })
            );
            assert_eq!(changed, order);
        }
    }
}

#[test]
fn a_final_order_cannot_be_filled() {
    for (order, from) in [
        (rejected(), OrderStatus::Rejected),
        (filled(), OrderStatus::Filled),
    ] {
        // The state is reported first, even if the quantity is wrong as well.
        for quantity in [10, 9] {
            let mut changed = order.clone();
            assert_eq!(
                changed.fill(price(200), shares(quantity), THIRD_EVENT, T2),
                Err(DomainError::IllegalStateTransition {
                    from,
                    to: OrderStatus::Filled
                })
            );
            assert_eq!(changed, order);
        }
    }
}

#[test]
fn a_fill_must_be_for_the_full_quantity() {
    let original = received(10);
    for quantity in [0, 9, 11] {
        let mut order = original.clone();
        assert_eq!(
            order.fill(price(100), shares(quantity), SECOND_EVENT, T1),
            Err(DomainError::FillQuantityMismatch {
                ordered: 10,
                filled: quantity
            })
        );
        assert_eq!(order, original);
    }
}

#[test]
fn a_fill_that_is_too_large_fails_and_changes_nothing() {
    let original = received(i64::MAX);
    let mut order = original.clone();
    assert_eq!(
        order.fill(price(2), shares(i64::MAX), SECOND_EVENT, T1),
        Err(DomainError::Overflow)
    );
    assert_eq!(order, original);
}

#[test]
fn an_order_can_still_finish_after_a_failed_fill() {
    let mut order = received(10);
    assert!(order.fill(price(100), shares(9), SECOND_EVENT, T1).is_err());
    let event = order.fill(price(100), shares(10), THIRD_EVENT, T2).unwrap();
    assert_eq!(event.id(), THIRD_EVENT);
    assert_eq!(order.updated_at(), T2);
}

/// The system clock can step backwards. The caller's time is kept as it is, and the
/// chain of statuses still shows what happened first.
#[test]
fn a_clock_that_steps_backwards_does_not_block_an_order() {
    let new = new_order(Side::Buy, shares(10));
    let (mut order, first) = Order::receive(new, SECOND_EVENT, T2).unwrap();
    let second = order
        .fill(price(100), shares(10), RECEIVED_EVENT, T0)
        .unwrap();
    assert!(second.created_at() < first.created_at());
    assert!(second.id() < first.id());
    assert_eq!(second.from(), Some(first.to()));
    assert_eq!((order.created_at(), order.updated_at()), (T2, T0));
}

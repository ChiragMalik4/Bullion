use async_trait::async_trait;
use domain::{
    Fill, InstrumentId, Order, OrderType, ProductType, Quantity, Quote, RejectionCode, Side,
};
use time::OffsetDateTime;

use super::ExecutionError;
use crate::ExecutionCapabilities;

/// What to execute. Made only from an [`Order`], so it is always valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderIntent {
    instrument_id: InstrumentId,
    side: Side,
    order_type: OrderType,
    product_type: ProductType,
    quantity: Quantity,
}

impl From<&Order> for OrderIntent {
    fn from(order: &Order) -> Self {
        Self {
            instrument_id: order.instrument_id(),
            side: order.side(),
            order_type: order.order_type(),
            product_type: order.product_type(),
            quantity: order.quantity(),
        }
    }
}

impl OrderIntent {
    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn side(&self) -> Side {
        self.side
    }

    pub const fn order_type(&self) -> OrderType {
        self.order_type
    }

    pub const fn product_type(&self) -> ProductType {
        self.product_type
    }

    pub const fn quantity(&self) -> Quantity {
        self.quantity
    }
}

/// Everything besides the order that decides its price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionContext {
    /// The one quote of this order: already checked by the caller, used for the price,
    /// and stored with the trade.
    pub quote: Quote,
    pub at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionOutcome {
    /// Executed in full.
    Filled(Fill),
    /// Refused for a business reason.
    Rejected(RejectionCode),
}

/// Decides how an accepted order is executed. Never receives a transaction, and never
/// sends anything to a real market.
#[async_trait]
pub trait ExecutionProvider: Send + Sync {
    fn capabilities(&self) -> ExecutionCapabilities;

    /// Called while the account is locked, so the paper adapter performs no I/O. It uses
    /// the quote it is given and looks up no other price.
    async fn execute(
        &self,
        intent: OrderIntent,
        context: ExecutionContext,
    ) -> Result<ExecutionOutcome, ExecutionError>;
}

#[cfg(test)]
mod tests {
    use domain::{AccountId, ClientOrderId, NewOrder, OrderEventId, OrderId, PortfolioId};
    use uuid::Uuid;

    use super::*;

    #[test]
    fn an_intent_repeats_its_order() {
        let id = Uuid::from_u128(7);
        let new = NewOrder {
            id: OrderId::from_uuid(id),
            account_id: AccountId::from_uuid(id),
            portfolio_id: PortfolioId::from_uuid(id),
            instrument_id: InstrumentId::from_uuid(id),
            client_order_id: ClientOrderId::from_uuid(id),
            side: Side::Sell,
            order_type: OrderType::Market,
            product_type: ProductType::Delivery,
            quantity: Quantity::new(3).unwrap(),
        };
        let at = OffsetDateTime::UNIX_EPOCH;
        let (order, _) = Order::receive(new, OrderEventId::from_uuid(id), at).unwrap();
        let intent = OrderIntent::from(&order);
        assert_eq!(intent.instrument_id(), new.instrument_id);
        assert_eq!(intent.side(), Side::Sell);
        assert_eq!(intent.order_type(), OrderType::Market);
        assert_eq!(intent.product_type(), ProductType::Delivery);
        assert_eq!(intent.quantity(), new.quantity);
    }
}

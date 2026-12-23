//! The order state machine (`ARCHITECTURE` §11.3).
//!
//! ```text
//! receive ──> RECEIVED ──fill────> FILLED    (final)
//!                      └─reject──> REJECTED  (final)
//! ```

mod event;
mod state;

#[cfg(test)]
mod tests;

use time::OffsetDateTime;

use crate::{
    AccountId, ClientOrderId, DomainError, InstrumentId, Money, OrderEventId, OrderId, PortfolioId,
    Price, Quantity,
};

pub use event::{OrderEvent, OrderEventKind};
pub use state::{OrderState, OrderStatus, RejectionCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrderType {
    /// Executes at once, at the current price.
    Market,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProductType {
    /// Shares are held until they are sold.
    Delivery,
}

/// What is needed to create an [`Order`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewOrder {
    pub id: OrderId,
    pub account_id: AccountId,
    pub portfolio_id: PortfolioId,
    /// The listing the user chose, and so the exchange.
    pub instrument_id: InstrumentId,
    pub client_order_id: ClientOrderId,
    pub side: Side,
    pub order_type: OrderType,
    pub product_type: ProductType,
    pub quantity: Quantity,
}

/// A user's instruction to buy or sell.
///
/// Its state changes only through [`reject`](Self::reject) and [`fill`](Self::fill).
/// Each returns exactly one event on success and leaves the order untouched on
/// failure. Times and IDs come from the caller, because the domain reads no clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    id: OrderId,
    account_id: AccountId,
    portfolio_id: PortfolioId,
    instrument_id: InstrumentId,
    client_order_id: ClientOrderId,
    side: Side,
    order_type: OrderType,
    product_type: ProductType,
    quantity: Quantity,
    state: OrderState,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl Order {
    /// Creates an order in the `RECEIVED` state, with its first event.
    ///
    /// Fails for a quantity of zero: such a request never becomes an order.
    pub fn receive(
        new: NewOrder,
        event_id: OrderEventId,
        at: OffsetDateTime,
    ) -> Result<(Self, OrderEvent), DomainError> {
        if new.quantity.is_zero() {
            return Err(DomainError::ZeroOrderQuantity);
        }
        let order = Self {
            id: new.id,
            account_id: new.account_id,
            portfolio_id: new.portfolio_id,
            instrument_id: new.instrument_id,
            client_order_id: new.client_order_id,
            side: new.side,
            order_type: new.order_type,
            product_type: new.product_type,
            quantity: new.quantity,
            state: OrderState::Received,
            created_at: at,
            updated_at: at,
        };
        let event = OrderEvent::new(event_id, order.id, OrderEventKind::Received, at);
        Ok((order, event))
    }

    /// Ends the order because a business rule refused it.
    pub fn reject(
        &mut self,
        code: RejectionCode,
        event_id: OrderEventId,
        at: OffsetDateTime,
    ) -> Result<OrderEvent, DomainError> {
        self.ensure_received(OrderStatus::Rejected)?;
        let kind = OrderEventKind::Rejected { code };
        Ok(self.finish(OrderState::Rejected { code }, kind, event_id, at))
    }

    /// Ends the order as executed at `price`.
    ///
    /// `quantity` must be the full quantity of the order; partial fills are not
    /// supported.
    pub fn fill(
        &mut self,
        price: Price,
        quantity: Quantity,
        event_id: OrderEventId,
        at: OffsetDateTime,
    ) -> Result<OrderEvent, DomainError> {
        self.ensure_received(OrderStatus::Filled)?;
        if quantity != self.quantity {
            return Err(DomainError::FillQuantityMismatch {
                ordered: self.quantity.shares(),
                filled: quantity.shares(),
            });
        }
        let value = price.checked_value(quantity)?;
        let state = OrderState::Filled { value };
        Ok(self.finish(state, OrderEventKind::Filled, event_id, at))
    }

    fn ensure_received(&self, to: OrderStatus) -> Result<(), DomainError> {
        match self.state {
            OrderState::Received => Ok(()),
            OrderState::Rejected { .. } | OrderState::Filled { .. } => {
                Err(DomainError::IllegalStateTransition {
                    from: self.status(),
                    to,
                })
            }
        }
    }

    /// The only place that changes an order. Every check comes before it.
    fn finish(
        &mut self,
        state: OrderState,
        kind: OrderEventKind,
        event_id: OrderEventId,
        at: OffsetDateTime,
    ) -> OrderEvent {
        self.state = state;
        self.updated_at = at;
        OrderEvent::new(event_id, self.id, kind, at)
    }

    pub const fn id(&self) -> OrderId {
        self.id
    }

    pub const fn account_id(&self) -> AccountId {
        self.account_id
    }

    pub const fn portfolio_id(&self) -> PortfolioId {
        self.portfolio_id
    }

    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn client_order_id(&self) -> ClientOrderId {
        self.client_order_id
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

    pub const fn state(&self) -> OrderState {
        self.state
    }

    pub const fn status(&self) -> OrderStatus {
        self.state.status()
    }

    pub const fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }

    /// The time of the last state change.
    pub const fn updated_at(&self) -> OffsetDateTime {
        self.updated_at
    }

    /// The full quantity once filled, otherwise zero.
    pub const fn filled_quantity(&self) -> Quantity {
        match self.state {
            OrderState::Filled { .. } => self.quantity,
            OrderState::Received | OrderState::Rejected { .. } => Quantity::ZERO,
        }
    }

    /// Price × quantity once filled, otherwise zero. Excludes charges.
    pub const fn filled_value(&self) -> Money {
        match self.state {
            OrderState::Filled { value } => value,
            OrderState::Received | OrderState::Rejected { .. } => Money::ZERO,
        }
    }

    pub const fn rejection_code(&self) -> Option<RejectionCode> {
        match self.state {
            OrderState::Rejected { code } => Some(code),
            OrderState::Received | OrderState::Filled { .. } => None,
        }
    }
}

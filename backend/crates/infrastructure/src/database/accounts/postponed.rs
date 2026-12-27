//! Orders, trades and holdings have no tables before Phase 7 (OQ-098). Every operation on
//! them is refused, and the transaction cannot be committed afterwards. An empty answer
//! would be wrong: "no order with this key" allows a second execution.

use application::ports::{
    HoldingRepository, OrderDetails, OrderRepository, RepositoryError, SecurityClosingQuote,
    StoredOrder, TradeReader, TradeRepository,
};
use async_trait::async_trait;
use domain::{
    ClientOrderId, Holding, Order, OrderEvent, OrderId, PortfolioId, SecurityId, TimeRange, Trade,
};

use super::transaction::AccountTransaction;

impl AccountTransaction {
    pub fn unsupported<T>(&mut self) -> Result<T, RepositoryError> {
        self.session.refuse(RepositoryError::Unsupported)
    }
}

#[async_trait]
impl OrderRepository for AccountTransaction {
    async fn find_by_client_order_id(
        &mut self,
        _: ClientOrderId,
    ) -> Result<Option<StoredOrder>, RepositoryError> {
        self.unsupported()
    }

    async fn insert(
        &mut self,
        _: &Order,
        _: &OrderEvent,
        _: &OrderDetails,
    ) -> Result<(), RepositoryError> {
        self.unsupported()
    }

    async fn record_transition(
        &mut self,
        _: &Order,
        _: &OrderEvent,
    ) -> Result<(), RepositoryError> {
        self.unsupported()
    }
}

#[async_trait]
impl TradeReader for AccountTransaction {
    async fn find_by_order(&mut self, _: OrderId) -> Result<Option<Trade>, RepositoryError> {
        self.unsupported()
    }

    async fn has_sale_between(
        &mut self,
        _: PortfolioId,
        _: SecurityId,
        _: TimeRange,
    ) -> Result<bool, RepositoryError> {
        self.unsupported()
    }
}

#[async_trait]
impl TradeRepository for AccountTransaction {
    async fn insert(&mut self, _: &Trade) -> Result<(), RepositoryError> {
        self.unsupported()
    }
}

#[async_trait]
impl HoldingRepository for AccountTransaction {
    async fn save(&mut self, _: &Holding) -> Result<(), RepositoryError> {
        self.unsupported()
    }

    async fn record_closing_quotes(
        &mut self,
        _: PortfolioId,
        _: &[SecurityClosingQuote],
    ) -> Result<(), RepositoryError> {
        self.unsupported()
    }
}

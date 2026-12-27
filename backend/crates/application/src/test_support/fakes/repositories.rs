//! The repositories, all on the private copy of one transaction. They refuse what the
//! keys and constraints of the database will refuse.

use async_trait::async_trait;
use domain::{
    ClientOrderId, Holding, HoldingData, LedgerEntry, LedgerEntryKind, Money, Order, OrderEvent,
    OrderId, OrderStatus, Portfolio, PortfolioId, SecurityId, Side, TimeRange, Trade,
};

use super::store::AccountData;
use super::transactions::InMemoryTransaction;
use crate::ports::{
    AccountReader, HoldingRepository, LedgerRepository, OrderDetails, OrderRepository,
    PortfolioRepository, RepositoryError, SecurityClosingQuote, StoredOrder, TradeReader,
    TradeRepository,
};

impl InMemoryTransaction {
    /// Runs one repository operation. A failure is remembered for good.
    fn run<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, RepositoryError>,
    ) -> Result<T, RepositoryError> {
        let planned = self.shared.faults.operation();
        let result = planned.and_then(|()| operation(self));
        self.failed |= result.is_err();
        result
    }

    /// Whether a condition holds for the committed data of any other account.
    fn elsewhere(&self, condition: impl Fn(&AccountData) -> bool) -> bool {
        let committed = self.shared.committed();
        let mut others = committed.accounts.values();
        others.any(|a| a.account.id != self.data.account.id && condition(a))
    }

    /// Whether a condition holds for this account or any other.
    fn anywhere(&self, condition: impl Fn(&AccountData) -> bool) -> bool {
        condition(&self.data) || self.elsewhere(condition)
    }

    /// The portfolio, if this account has it and it may still change.
    fn writable(
        &self,
        id: PortfolioId,
        absent: RepositoryError,
    ) -> Result<&Portfolio, RepositoryError> {
        match self.data.portfolio(id) {
            Some(portfolio) if portfolio.is_active() => Ok(portfolio),
            Some(_) => Err(RepositoryError::NotWritable),
            None if self.elsewhere(|a| a.portfolio(id).is_some()) => {
                Err(RepositoryError::WrongAccount)
            }
            None => Err(absent),
        }
    }

    fn insert_order(
        &mut self,
        order: &Order,
        event: &OrderEvent,
        details: &OrderDetails,
    ) -> Result<(), RepositoryError> {
        if order.account_id() != self.data.account.id {
            return Err(RepositoryError::WrongAccount);
        }
        self.writable(order.portfolio_id(), RepositoryError::MissingReference)?;
        let listed = self
            .shared
            .committed()
            .listings
            .contains_key(&order.instrument_id());
        if !listed || event.order_id() != order.id() {
            return Err(RepositoryError::MissingReference);
        }
        let key_used = |o: &StoredOrder| o.order.client_order_id() == order.client_order_id();
        if self.data.orders.iter().any(key_used)
            || self.anywhere(|a| a.orders.iter().any(|o| o.order.id() == order.id()))
            || self.anywhere(|a| a.events.iter().any(|e| e.id() == event.id()))
        {
            return Err(RepositoryError::Duplicate);
        }
        self.data.orders.push(StoredOrder {
            order: order.clone(),
            details: details.clone(),
        });
        self.data.events.push(*event);
        Ok(())
    }

    fn change_order(&mut self, order: &Order, event: &OrderEvent) -> Result<(), RepositoryError> {
        if order.account_id() != self.data.account.id {
            return Err(RepositoryError::WrongAccount);
        }
        self.writable(order.portfolio_id(), RepositoryError::NotFound)?;
        if event.order_id() != order.id() {
            return Err(RepositoryError::MissingReference);
        }
        if self.anywhere(|a| a.events.iter().any(|e| e.id() == event.id())) {
            return Err(RepositoryError::Duplicate);
        }
        let mut orders = self.data.orders.iter_mut();
        let stored = orders
            .find(|o| o.order.id() == order.id())
            .ok_or(RepositoryError::NotFound)?;
        if stored.order.status() != OrderStatus::Received {
            return Err(RepositoryError::NotWritable);
        }
        stored.order = order.clone();
        self.data.events.push(*event);
        Ok(())
    }

    fn insert_trade(&mut self, trade: &Trade) -> Result<(), RepositoryError> {
        let new = trade.data();
        self.writable(new.portfolio_id, RepositoryError::MissingReference)?;
        let matches = |o: &StoredOrder| {
            o.order.id() == new.order_id
                && o.order.portfolio_id() == new.portfolio_id
                && o.order.instrument_id() == new.instrument_id
        };
        let security = self
            .shared
            .committed()
            .listings
            .get(&new.instrument_id)
            .copied();
        if !self.data.orders.iter().any(matches) || security != Some(new.security_id) {
            return Err(RepositoryError::MissingReference);
        }
        if self.anywhere(|a| a.trades.iter().any(|t| t.data().id == new.id)) {
            return Err(RepositoryError::Duplicate);
        }
        self.data.trades.push(trade.clone());
        Ok(())
    }

    fn append_entry(&mut self, entry: &LedgerEntry) -> Result<(), RepositoryError> {
        let new = entry.data();
        self.writable(new.portfolio_id, RepositoryError::MissingReference)?;
        let known = match new.kind {
            LedgerEntryKind::InitialCredit => true,
            LedgerEntryKind::BuyDebit { trade_id }
            | LedgerEntryKind::SellCredit { trade_id }
            | LedgerEntryKind::ChargesDebit { trade_id } => {
                self.data.trades.iter().any(|t| t.data().id == trade_id)
            }
        };
        if !known {
            return Err(RepositoryError::MissingReference);
        }
        let second_credit = new.kind == LedgerEntryKind::InitialCredit
            && self.data.ledger.iter().any(|e| {
                e.data().portfolio_id == new.portfolio_id
                    && e.data().kind == LedgerEntryKind::InitialCredit
            });
        if second_credit || self.anywhere(|a| a.ledger.iter().any(|e| e.data().id == new.id)) {
            return Err(RepositoryError::Duplicate);
        }
        self.data.ledger.push(*entry);
        Ok(())
    }

    fn save_holding(&mut self, holding: &Holding) -> Result<(), RepositoryError> {
        let new = holding.data();
        self.writable(new.portfolio_id, RepositoryError::MissingReference)?;
        let known = {
            let committed = self.shared.committed();
            committed.listings.values().any(|s| *s == new.security_id)
        };
        if !known {
            return Err(RepositoryError::MissingReference);
        }
        match self.holding_position(new.portfolio_id, new.security_id) {
            Some(position) => self.data.holdings[position] = holding.clone(),
            None => self.data.holdings.push(holding.clone()),
        }
        Ok(())
    }

    fn holding_position(&self, portfolio: PortfolioId, security: SecurityId) -> Option<usize> {
        self.data.holdings.iter().position(|h| {
            let data = h.data();
            data.portfolio_id == portfolio && data.security_id == security
        })
    }

    fn close_holding(
        &mut self,
        portfolio: PortfolioId,
        closing: &SecurityClosingQuote,
    ) -> Result<(), RepositoryError> {
        self.writable(portfolio, RepositoryError::NotFound)?;
        let position = self.holding_position(portfolio, closing.security_id);
        let position = position.ok_or(RepositoryError::NotFound)?;
        let current = self.data.holdings[position].data();
        if current.quantity.is_zero() {
            return Err(RepositoryError::NotFound);
        }
        if current.closing_quote.is_some() {
            return Err(RepositoryError::NotWritable);
        }
        let closed = HoldingData {
            closing_quote: Some(closing.quote.clone()),
            ..current.clone()
        };
        self.data.holdings[position] =
            Holding::new(closed).map_err(RepositoryError::InvalidRecord)?;
        Ok(())
    }

    fn insert_portfolio(&mut self, portfolio: &Portfolio) -> Result<(), RepositoryError> {
        let new = portfolio.data();
        if new.account_id != self.data.account.id {
            return Err(RepositoryError::WrongAccount);
        }
        let second_active =
            portfolio.is_active() && self.data.portfolios.iter().any(Portfolio::is_active);
        if second_active || self.anywhere(|a| a.portfolio(new.id).is_some()) {
            return Err(RepositoryError::Duplicate);
        }
        self.data.portfolios.push(*portfolio);
        Ok(())
    }

    fn save_portfolio(
        &mut self,
        portfolio: &Portfolio,
        expected_version: u64,
    ) -> Result<(), RepositoryError> {
        let new = portfolio.data();
        if new.account_id != self.data.account.id {
            return Err(RepositoryError::WrongAccount);
        }
        let stored = self.writable(new.id, RepositoryError::NotFound)?;
        if stored.data().version != expected_version {
            return Err(RepositoryError::VersionConflict);
        }
        let old = stored.data();
        if (old.initial_capital, old.created_at) != (new.initial_capital, new.created_at) {
            return Err(RepositoryError::NotWritable);
        }
        let mut portfolios = self.data.portfolios.iter_mut();
        if let Some(stored) = portfolios.find(|p| p.data().id == new.id) {
            *stored = *portfolio;
        }
        Ok(())
    }
}

#[async_trait]
impl OrderRepository for InMemoryTransaction {
    async fn find_by_client_order_id(
        &mut self,
        id: ClientOrderId,
    ) -> Result<Option<StoredOrder>, RepositoryError> {
        self.run(|tx| {
            let mut orders = tx.data.orders.iter();
            Ok(orders.find(|o| o.order.client_order_id() == id).cloned())
        })
    }

    async fn insert(
        &mut self,
        order: &Order,
        event: &OrderEvent,
        details: &OrderDetails,
    ) -> Result<(), RepositoryError> {
        self.run(|tx| tx.insert_order(order, event, details))
    }

    async fn record_transition(
        &mut self,
        order: &Order,
        event: &OrderEvent,
    ) -> Result<(), RepositoryError> {
        self.run(|tx| tx.change_order(order, event))
    }
}

#[async_trait]
impl TradeReader for InMemoryTransaction {
    async fn find_by_order(&mut self, id: OrderId) -> Result<Option<Trade>, RepositoryError> {
        self.run(|tx| {
            let mut trades = tx.data.trades.iter();
            Ok(trades.find(|t| t.data().order_id == id).cloned())
        })
    }

    async fn has_sale_between(
        &mut self,
        portfolio_id: PortfolioId,
        security_id: SecurityId,
        period: TimeRange,
    ) -> Result<bool, RepositoryError> {
        self.run(|tx| {
            Ok(tx.data.trades.iter().map(Trade::data).any(|t| {
                t.side == Side::Sell
                    && t.portfolio_id == portfolio_id
                    && t.security_id == security_id
                    && period.contains(t.fill.executed_at())
            }))
        })
    }
}

#[async_trait]
impl TradeRepository for InMemoryTransaction {
    async fn insert(&mut self, trade: &Trade) -> Result<(), RepositoryError> {
        self.run(|tx| tx.insert_trade(trade))
    }
}

#[async_trait]
impl LedgerRepository for InMemoryTransaction {
    async fn append(&mut self, entries: &[LedgerEntry]) -> Result<(), RepositoryError> {
        self.run(|tx| entries.iter().try_for_each(|e| tx.append_entry(e)))
    }

    async fn balance(&mut self, portfolio_id: PortfolioId) -> Result<Money, RepositoryError> {
        self.run(|tx| {
            if tx.data.portfolio(portfolio_id).is_none() {
                return Err(RepositoryError::NotFound);
            }
            let entries = tx.data.ledger.iter().map(LedgerEntry::data);
            let amounts = entries
                .filter(|e| e.portfolio_id == portfolio_id)
                .map(|e| e.amount);
            Money::checked_sum(amounts).map_err(RepositoryError::InvalidRecord)
        })
    }
}

#[async_trait]
impl HoldingRepository for InMemoryTransaction {
    async fn save(&mut self, holding: &Holding) -> Result<(), RepositoryError> {
        self.run(|tx| tx.save_holding(holding))
    }

    async fn record_closing_quotes(
        &mut self,
        portfolio_id: PortfolioId,
        quotes: &[SecurityClosingQuote],
    ) -> Result<(), RepositoryError> {
        self.run(|tx| {
            quotes
                .iter()
                .try_for_each(|quote| tx.close_holding(portfolio_id, quote))
        })
    }
}

#[async_trait]
impl PortfolioRepository for InMemoryTransaction {
    async fn insert(&mut self, portfolio: &Portfolio) -> Result<(), RepositoryError> {
        self.run(|tx| tx.insert_portfolio(portfolio))
    }

    async fn save(
        &mut self,
        portfolio: &Portfolio,
        expected_version: u64,
    ) -> Result<(), RepositoryError> {
        self.run(|tx| tx.save_portfolio(portfolio, expected_version))
    }
}

#[async_trait]
impl AccountReader for InMemoryTransaction {
    async fn find_portfolio(
        &mut self,
        id: PortfolioId,
    ) -> Result<Option<Portfolio>, RepositoryError> {
        self.run(|tx| Ok(tx.data.portfolio(id).copied()))
    }

    async fn active_portfolio(&mut self) -> Result<Option<Portfolio>, RepositoryError> {
        self.run(|tx| {
            let mut portfolios = tx.data.portfolios.iter();
            Ok(portfolios.find(|p| p.is_active()).copied())
        })
    }

    async fn find_holding(
        &mut self,
        portfolio_id: PortfolioId,
        security_id: SecurityId,
    ) -> Result<Option<Holding>, RepositoryError> {
        self.run(|tx| {
            let position = tx.holding_position(portfolio_id, security_id);
            Ok(position.map(|p| tx.data.holdings[p].clone()))
        })
    }

    async fn open_holdings(
        &mut self,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, RepositoryError> {
        self.run(|tx| {
            let holdings = tx.data.holdings.iter();
            Ok(holdings
                .filter(|h| h.data().portfolio_id == portfolio_id)
                .filter(|h| !h.data().quantity.is_zero())
                .cloned()
                .collect())
        })
    }
}

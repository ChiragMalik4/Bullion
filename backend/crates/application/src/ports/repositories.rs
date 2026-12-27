//! Access to stored records within one transaction.
//!
//! Every operation applies to the account of the transaction. Records of another account
//! are treated as absent when read, and refused with `WrongAccount` when written. After
//! any operation fails, the transaction cannot be committed.
//!
//! A new record with an ID or key that is already in use is a `Duplicate`; one that
//! refers to something unknown is a `MissingReference`. An archived portfolio, and
//! everything in it, is `NotWritable`.

use async_trait::async_trait;
use domain::{
    ClientOrderId, ClosingQuote, Holding, LedgerEntry, MarketSession, Money, Order, OrderEvent,
    OrderId, Portfolio, PortfolioId, ProviderCode, SecurityId, TimeRange, Trade,
};

use super::RepositoryError;

/// SHA-256 of a canonical order request. Tells a repeated request from a different one
/// that reuses its idempotency key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestHash(pub [u8; 32]);

/// What is stored with an order besides the order itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderDetails {
    pub request_hash: RequestHash,
    pub execution_provider: ProviderCode,
    /// The session when the order arrived.
    pub market_session: MarketSession,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredOrder {
    pub order: Order,
    pub details: OrderDetails,
}

/// Orders and their events. Both are always written together, so no change goes
/// unrecorded.
#[async_trait]
pub trait OrderRepository: Send {
    /// Looks for the order that already used this idempotency key, in any portfolio of the
    /// account.
    async fn find_by_client_order_id(
        &mut self,
        id: ClientOrderId,
    ) -> Result<Option<StoredOrder>, RepositoryError>;

    /// Stores a new order with its first event.
    async fn insert(
        &mut self,
        order: &Order,
        event: &OrderEvent,
        details: &OrderDetails,
    ) -> Result<(), RepositoryError>;

    /// Stores a change of state with its event. An order that is already filled or
    /// rejected is `NotWritable`.
    async fn record_transition(
        &mut self,
        order: &Order,
        event: &OrderEvent,
    ) -> Result<(), RepositoryError>;
}

/// Read access to trades.
#[async_trait]
pub trait TradeReader: Send {
    async fn find_by_order(&mut self, id: OrderId) -> Result<Option<Trade>, RepositoryError>;

    /// Whether the portfolio sold the security in this period, on any exchange. Decides
    /// whether a charge that applies once a day is due.
    async fn has_sale_between(
        &mut self,
        portfolio_id: PortfolioId,
        security_id: SecurityId,
        period: TimeRange,
    ) -> Result<bool, RepositoryError>;
}

/// Write access to trades. Reachable only by settlement.
#[async_trait]
pub trait TradeRepository: Send {
    /// Stores the trade with its seven charges. Its order must be stored for the same
    /// portfolio and listing, and the listing must belong to its security. Trades are
    /// never changed or removed.
    async fn insert(&mut self, trade: &Trade) -> Result<(), RepositoryError>;
}

/// The append-only cash ledger.
#[async_trait]
pub trait LedgerRepository: Send {
    /// A second initial credit of one portfolio is a `Duplicate`.
    async fn append(&mut self, entries: &[LedgerEntry]) -> Result<(), RepositoryError>;

    /// The sum of all entries, which must equal the portfolio's cash. `NotFound` if the
    /// account has no such portfolio.
    async fn balance(&mut self, portfolio_id: PortfolioId) -> Result<Money, RepositoryError>;
}

/// The final price of one held security at a portfolio reset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityClosingQuote {
    pub security_id: SecurityId,
    pub quote: ClosingQuote,
}

#[async_trait]
pub trait HoldingRepository: Send {
    /// Creates or replaces the holding of one security.
    async fn save(&mut self, holding: &Holding) -> Result<(), RepositoryError>;

    /// Sets the final price of holdings that are still open. `NotFound` if one is not
    /// open, `NotWritable` if its price is already set.
    async fn record_closing_quotes(
        &mut self,
        portfolio_id: PortfolioId,
        quotes: &[SecurityClosingQuote],
    ) -> Result<(), RepositoryError>;
}

#[async_trait]
pub trait PortfolioRepository: Send {
    /// Stores a new portfolio. A second active one is a `Duplicate`.
    async fn insert(&mut self, portfolio: &Portfolio) -> Result<(), RepositoryError>;

    /// Replaces an active portfolio. Fails with `VersionConflict` unless the stored
    /// version is `expected_version`, and with `NotWritable` if the initial capital or the
    /// time of creation would change.
    async fn save(
        &mut self,
        portfolio: &Portfolio,
        expected_version: u64,
    ) -> Result<(), RepositoryError>;
}

/// Read access to the portfolios and holdings of the account.
#[async_trait]
pub trait AccountReader: Send {
    async fn find_portfolio(
        &mut self,
        id: PortfolioId,
    ) -> Result<Option<Portfolio>, RepositoryError>;

    async fn active_portfolio(&mut self) -> Result<Option<Portfolio>, RepositoryError>;

    async fn find_holding(
        &mut self,
        portfolio_id: PortfolioId,
        security_id: SecurityId,
    ) -> Result<Option<Holding>, RepositoryError>;

    /// Holdings with at least one share.
    async fn open_holdings(
        &mut self,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, RepositoryError>;
}

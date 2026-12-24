//! Entities, value objects and business rules.
//!
//! Pure: no I/O, no async runtime, no wall clock and no randomness. Depends on no
//! other Bullion crate.

mod accounts;
mod error;
mod ids;
mod market;
mod money;
mod order;
mod price;
mod quantity;
mod reference;
mod rounding;
mod text;
mod trading;

pub use accounts::{
    Balances, ClosingQuote, Holding, HoldingData, LedgerEntry, LedgerEntryData, LedgerEntryKind,
    Portfolio, PortfolioData, PortfolioStatus,
};
pub use error::DomainError;
pub use ids::{
    AccountId, ClientOrderId, CompanyId, InstrumentId, LedgerEntryId, OrderEventId, OrderId,
    PortfolioId, SecurityId, TradeId, UserId,
};
pub use market::{
    Candle, CandleSeries, Candles, Depth, DepthBook, DepthLevel, DepthUpdate, Freshness,
    IndexValue, Interval, MarketSession, Origin, Provenance, ProviderCode, Quote, QuotePrices,
    QuoteUpdate, QuotedPrice, SourceType, TimeRange,
};
pub use money::{Money, ProportionalSplit};
pub use order::{
    NewOrder, Order, OrderEvent, OrderEventKind, OrderState, OrderStatus, OrderType, ProductType,
    RejectionCode, Side,
};
pub use price::Price;
pub use quantity::Quantity;
pub use reference::{
    CatalogueData, CompanyRecord, Exchange, IndexRecord, InstrumentCatalogue, InstrumentType, Isin,
    ListingRecord, ListingStatus, SecurityRecord, SecurityType,
};
pub use rounding::RoundingMode;
pub use text::{ChargeScheduleVersion, CompanyKey, DisplayName, ProviderKey, Symbol};
pub use trading::{
    ChargeBasis, ChargeBreakdown, ChargeComponent, ChargeLine, Fill, SaleResult, Trade, TradeData,
};

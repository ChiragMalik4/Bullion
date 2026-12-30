//! Entities, value objects and business rules.
//!
//! Pure: no I/O, no async runtime, no wall clock and no randomness. Depends on no
//! other Bullion crate.

mod accounts;
mod error;
mod identity;
mod ids;
mod market;
mod money;
mod order;
mod price;
mod quantity;
mod reference;
mod rounding;
mod security;
mod sessions;
mod text;
mod trading;

pub use accounts::{
    Balances, ClosingQuote, Holding, HoldingData, INITIAL_CAPITAL, LedgerEntry, LedgerEntryData,
    LedgerEntryKind, Portfolio, PortfolioData, PortfolioStatus,
};
pub use error::DomainError;
pub use identity::{FIRST_WATCHLIST_NAME, NOTICE_VERSION, UserName};
pub use ids::{
    AccountId, AuditEntryId, ClientOrderId, CompanyId, EmailCodeId, InstrumentId, LedgerEntryId,
    OrderEventId, OrderId, PortfolioId, RefreshTokenId, SecurityId, SessionId, TokenId, TradeId,
    UserId, WatchlistId, WrongCodeId,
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
pub use security::{
    AccessClaims, AccessToken, ActiveCode, CodeDecision, CodeHash, CodeHistory, CodePurpose,
    CodeSubject, EMAILS_THAT_COUNT, EmailAddress, EmailCode, Password, PasswordError, PasswordHash,
    RefreshToken, RefreshTokenHash, next_email_allowed_at, policy,
};
pub use sessions::{DeviceLabel, RefreshDecision, RefreshState, SessionEndReason, SessionPosition};
pub use text::{ChargeScheduleVersion, CompanyKey, DisplayName, ProviderKey, Symbol};
pub use trading::{
    ChargeBasis, ChargeBreakdown, ChargeComponent, ChargeLine, Fill, SaleResult, Trade, TradeData,
};

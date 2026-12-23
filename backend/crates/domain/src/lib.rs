//! Entities, value objects and business rules.
//!
//! Pure: no I/O, no async runtime, no wall clock and no randomness. Depends on no
//! other Bullion crate.

mod error;
mod ids;
mod money;
mod price;
mod quantity;
mod rounding;

pub use error::DomainError;
pub use ids::{
    AccountId, CompanyId, InstrumentId, LedgerEntryId, OrderId, PortfolioId, SecurityId, TradeId,
    UserId,
};
pub use money::{Money, ProportionalSplit};
pub use price::Price;
pub use quantity::Quantity;
pub use rounding::RoundingMode;

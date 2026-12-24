use rust_decimal::Decimal;
use thiserror::Error;

use crate::{ChargeComponent, Freshness, OrderStatus, SourceType};

/// A business rule or value constraint was violated.
///
/// Messages are for logs and developers, not for users.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("arithmetic overflow")]
    Overflow,
    #[error("a price must be above zero, got {paise} paise")]
    InvalidPrice { paise: i64 },
    #[error("a quantity must not be negative, got {shares}")]
    InvalidQuantity { shares: i64 },
    #[error("cannot take {requested} shares out of {held}")]
    QuantityExceedsHeld { requested: i64, held: i64 },
    #[error("cannot split an amount over a quantity of zero")]
    SplitOverZeroQuantity,
    #[error("cannot split a negative amount: {paise} paise")]
    NegativeSplit { paise: i64 },
    #[error("an order needs at least one share")]
    ZeroOrderQuantity,
    #[error("an order of {ordered} shares cannot be filled with {filled}")]
    FillQuantityMismatch { ordered: i64, filled: i64 },
    /// A programming error, not a business outcome: the caller must roll back.
    #[error("an order cannot change from {from:?} to {to:?}")]
    IllegalStateTransition { from: OrderStatus, to: OrderStatus },
    #[error("not a valid {kind}")]
    InvalidText { kind: &'static str },
    #[error("not a valid Indian ISIN")]
    InvalidIsin,
    #[error("an index value must be above zero, got {hundredths} hundredths")]
    InvalidIndexValue { hundredths: i64 },
    #[error("a time range must end after it starts")]
    EmptyTimeRange,
    #[error("simulated data cannot be delayed, got {delay_seconds} s")]
    DelayedSimulation { delay_seconds: u32 },
    #[error("{source_type:?} is not live market data")]
    NotLiveData { source_type: SourceType },
    #[error("freshness {freshness:?} does not fit this kind of data")]
    FreshnessMismatch { freshness: Freshness },
    #[error("a price lies outside its low and high")]
    PriceOutsideRange,
    #[error("the best bid is above the best ask")]
    CrossedBook,
    #[error("a price level has no shares")]
    EmptyPriceLevel,
    #[error("depth levels must be best first, without repeated prices")]
    UnorderedDepth,
    #[error("candles must be oldest first, without repeated times")]
    UnorderedCandles,
    #[error("a fill needs at least one share")]
    EmptyFill,
    #[error("a trade must record all seven charges once; {component:?} is missing")]
    MissingCharge { component: ChargeComponent },
    #[error("this amount must not be negative, got {paise} paise")]
    NegativeAmount { paise: i64 },
    #[error("a rate must not be negative, got {rate}")]
    NegativeRate { rate: Decimal },
    #[error("a sale needs a sale result, and a purchase must not have one")]
    SaleResultMismatch,
    #[error("the reference quote belongs to another instrument")]
    QuoteOfAnotherInstrument,
    #[error("a portfolio needs an initial capital above zero")]
    NoInitialCapital,
    #[error("the quantity, cost, charges and closing quote of a holding do not fit together")]
    InconsistentHolding,
    #[error("a ledger entry of this kind cannot be {paise} paise")]
    InvalidLedgerAmount { paise: i64 },
    #[error("the catalogue contains a {kind} twice")]
    DuplicateRecord { kind: &'static str },
    #[error("the catalogue refers to a {kind} it does not contain")]
    UnknownRecord { kind: &'static str },
    #[error("a lot needs at least one share")]
    ZeroLotSize,
}

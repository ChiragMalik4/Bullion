use thiserror::Error;

use crate::OrderStatus;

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
}

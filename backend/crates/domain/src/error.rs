use thiserror::Error;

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
}

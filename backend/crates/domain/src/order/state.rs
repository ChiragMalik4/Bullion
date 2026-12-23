use crate::Money;

/// Where an order is in its lifecycle (`ARCHITECTURE` §11.3), with the data that
/// belongs to that state. A rejection without a code, or a fill without a value,
/// cannot be expressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderState {
    /// Accepted for processing. Exists only inside the transaction that also
    /// finishes the order; it is never committed as a final result.
    Received,
    /// Final: a business rule refused the order.
    Rejected { code: RejectionCode },
    /// Final: executed in full. `value` is price × quantity, before charges.
    Filled { value: Money },
}

impl OrderState {
    pub const fn status(self) -> OrderStatus {
        match self {
            Self::Received => OrderStatus::Received,
            Self::Rejected { .. } => OrderStatus::Rejected,
            Self::Filled { .. } => OrderStatus::Filled,
        }
    }
}

/// The name of an [`OrderState`], without its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrderStatus {
    Received,
    Rejected,
    Filled,
}

/// Why a business rule refused an order (`API_SPECIFICATION` §5.9).
///
/// A rejection is a normal, stored outcome, not an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RejectionCode {
    MarketClosed,
    InstrumentNotTradable,
    /// Not a multiple of the lot size. A quantity of zero or less never becomes an
    /// order at all.
    InvalidQuantity,
    /// Includes a missing price on the side the order needs.
    QuoteUnavailable,
    QuoteStale,
    InsufficientFunds,
    InsufficientHoldings,
    /// The execution provider **definitely** did not execute the order.
    ///
    /// Never use this when the outcome is unknown, for example after a timeout: the
    /// order may have been executed, and a rejection would be final and wrong.
    ExecutionProviderError,
}

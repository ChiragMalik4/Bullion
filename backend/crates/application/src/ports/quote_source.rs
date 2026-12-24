use domain::{InstrumentId, Quote};

/// The latest quotes held in memory by the market-data hub.
pub trait QuoteSource: Send + Sync {
    /// `None` if no quote has arrived yet. Performs no I/O, so it may be called while
    /// an account is locked.
    fn latest_quote(&self, instrument_id: InstrumentId) -> Option<Quote>;
}

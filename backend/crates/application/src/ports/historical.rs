use async_trait::async_trait;
use domain::{CandleSeries, InstrumentId, Interval, TimeRange};

use super::ProviderError;
use crate::HistoricalCapabilities;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandleRequest {
    pub instrument_id: InstrumentId,
    pub interval: Interval,
    /// Selects candles by the start of their period.
    pub range: TimeRange,
}

/// Supplies past candles.
#[async_trait]
pub trait HistoricalDataProvider: Send + Sync {
    fn capabilities(&self) -> HistoricalCapabilities;

    /// The candles that exist in the range; possibly none. An interval that the
    /// provider lacks is `Unsupported`, never approximated.
    async fn get_candles(&self, request: CandleRequest) -> Result<CandleSeries, ProviderError>;
}

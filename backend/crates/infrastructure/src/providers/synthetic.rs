use application::ports::{CandleRequest, HistoricalDataProvider, ProviderError};
use application::{Capability, DataKind, HistoricalCapabilities, UnavailableReason};
use async_trait::async_trait;
use domain::{CandleSeries, DomainError, ProviderCode};

/// `HISTORICAL_DATA_PROVIDER=synthetic`. A stub until Phase 5.
#[derive(Debug)]
pub struct SyntheticHistoryAdapter {
    provider: ProviderCode,
}

impl SyntheticHistoryAdapter {
    pub fn new() -> Result<Self, DomainError> {
        let provider = ProviderCode::new(super::SIMULATOR)?;
        Ok(Self { provider })
    }
}

#[async_trait]
impl HistoricalDataProvider for SyntheticHistoryAdapter {
    fn capabilities(&self) -> HistoricalCapabilities {
        HistoricalCapabilities {
            data_kind: DataKind::Simulated,
            features: Capability::Unavailable(UnavailableReason::NotImplemented),
        }
    }

    async fn get_candles(&self, _: CandleRequest) -> Result<CandleSeries, ProviderError> {
        Err(super::not_implemented(&self.provider))
    }
}

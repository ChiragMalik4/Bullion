use application::ports::{
    LiveMarketDataProvider, MarketEvent, MarketSnapshot, ProviderError, SubscriptionRequest,
};
use application::{Capability, DataKind, LiveCapabilities, UnavailableReason};
use async_trait::async_trait;
use domain::{DomainError, InstrumentId, ProviderCode};
use futures_core::stream::BoxStream;

/// `LIVE_MARKET_DATA_PROVIDER=simulated`. A stub until Phase 5.
#[derive(Debug)]
pub struct SimulatedLiveAdapter {
    provider: ProviderCode,
}

impl SimulatedLiveAdapter {
    pub fn new() -> Result<Self, DomainError> {
        let provider = ProviderCode::new(super::SIMULATOR)?;
        Ok(Self { provider })
    }
}

#[async_trait]
impl LiveMarketDataProvider for SimulatedLiveAdapter {
    fn capabilities(&self) -> LiveCapabilities {
        LiveCapabilities {
            data_kind: DataKind::Simulated,
            features: Capability::Unavailable(UnavailableReason::NotImplemented),
        }
    }

    async fn subscribe(
        &self,
        _: SubscriptionRequest,
    ) -> Result<BoxStream<'static, MarketEvent>, ProviderError> {
        Err(super::not_implemented(&self.provider))
    }

    async fn snapshot(&self, _: InstrumentId) -> Result<MarketSnapshot, ProviderError> {
        Err(super::not_implemented(&self.provider))
    }
}

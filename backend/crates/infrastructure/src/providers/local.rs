use application::ports::{InstrumentProvider, ProviderError};
use application::{Capability, InstrumentCapabilities, UnavailableReason};
use async_trait::async_trait;
use domain::{DomainError, InstrumentCatalogue, ProviderCode};

/// `INSTRUMENT_PROVIDER=local`. A stub until Phase 4.
#[derive(Debug)]
pub struct LocalInstrumentAdapter {
    provider: ProviderCode,
}

impl LocalInstrumentAdapter {
    pub fn new() -> Result<Self, DomainError> {
        let provider = ProviderCode::new("local")?;
        Ok(Self { provider })
    }
}

#[async_trait]
impl InstrumentProvider for LocalInstrumentAdapter {
    fn capabilities(&self) -> InstrumentCapabilities {
        InstrumentCapabilities {
            features: Capability::Unavailable(UnavailableReason::NotImplemented),
        }
    }

    async fn fetch_catalogue(&self) -> Result<InstrumentCatalogue, ProviderError> {
        Err(super::not_implemented(&self.provider))
    }
}

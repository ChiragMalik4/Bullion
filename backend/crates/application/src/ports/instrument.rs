use async_trait::async_trait;
use domain::InstrumentCatalogue;

use super::ProviderError;
use crate::InstrumentCapabilities;

/// Supplies reference data: companies, securities, listings and indices.
#[async_trait]
pub trait InstrumentProvider: Send + Sync {
    fn capabilities(&self) -> InstrumentCapabilities;

    /// Everything the provider knows. Called by the instrument sync, never per request.
    async fn fetch_catalogue(&self) -> Result<InstrumentCatalogue, ProviderError>;
}

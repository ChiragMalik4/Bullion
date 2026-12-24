use async_trait::async_trait;
use domain::{Exchange, InstrumentCatalogue, InstrumentType};

use super::mode::{Mode, Switch};
use crate::ports::{InstrumentProvider, ProviderError};
use crate::{InstrumentCapabilities, InstrumentFeatures};

/// Returns the catalogue it was given.
#[derive(Debug)]
pub struct FakeInstrumentProvider {
    switch: Switch,
    catalogue: InstrumentCatalogue,
}

impl FakeInstrumentProvider {
    pub fn new(catalogue: InstrumentCatalogue) -> Self {
        Self {
            switch: Switch::working("fake-instruments"),
            catalogue,
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.switch.set(mode);
    }
}

#[async_trait]
impl InstrumentProvider for FakeInstrumentProvider {
    fn capabilities(&self) -> InstrumentCapabilities {
        let features = self.switch.capability(|| InstrumentFeatures {
            exchanges: vec![Exchange::Nse, Exchange::Bse],
            instrument_types: vec![InstrumentType::Equity, InstrumentType::Index],
            incremental_sync: false,
        });
        InstrumentCapabilities { features }
    }

    async fn fetch_catalogue(&self) -> Result<InstrumentCatalogue, ProviderError> {
        self.switch.check()?;
        Ok(self.catalogue.clone())
    }
}

//! The composition root: the only place that names concrete adapters.
//!
//! A new adapter needs a value in `config` and an arm here. The matches have no wildcard,
//! so the compiler points at whatever is missing.

use std::sync::Arc;

use application::ports::{HistoricalDataProvider, LiveMarketDataProvider};
use application::{
    ApprovalError, ApprovedProviders, Providers, ReadinessService, RequestIdService,
};
use domain::DomainError;
use infrastructure::{
    LocalInstrumentAdapter, PaperExecutionAdapter, SimulatedLiveAdapter, SyntheticHistoryAdapter,
    UuidV7Generator, VirtualAccountAdapter,
};

use crate::config::{
    AccountChoice, Config, EXECUTION_PROVIDER, ExecutionChoice, HISTORICAL_DATA_PROVIDER,
    HistoricalChoice, INSTRUMENT_PROVIDER, InstrumentChoice, LIVE_MARKET_DATA_PROVIDER, LiveChoice,
};

/// The crates whose log lines follow LOG_LEVEL.
pub const CRATES: [&str; 6] = [
    "api",
    "application",
    "domain",
    "infrastructure",
    "server",
    "simulator",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositionError {
    /// The adapter chosen by this setting could not be made.
    Adapter(&'static str, DomainError),
    Refused(ApprovalError),
}

/// The services of a running server. The ports behind them stay hidden.
pub struct Services {
    pub readiness: Arc<ReadinessService>,
    pub request_ids: RequestIdService,
}

/// Makes the configured adapters, has them approved and gives them to the services. There
/// is no database yet that could have recorded a mode (Phase 3).
pub fn compose(config: &Config) -> Result<Services, CompositionError> {
    let approved = ApprovedProviders::approve(providers(config)?, config.mode.value, None)
        .map_err(CompositionError::Refused)?;
    Ok(Services {
        readiness: Arc::new(ReadinessService::new(Arc::new(approved))),
        request_ids: RequestIdService::new(Arc::new(UuidV7Generator)),
    })
}

fn providers(config: &Config) -> Result<Providers, CompositionError> {
    let failed = |setting| move |error| CompositionError::Adapter(setting, error);
    let instruments = match config.instruments.value {
        InstrumentChoice::Local => {
            LocalInstrumentAdapter::new().map_err(failed(INSTRUMENT_PROVIDER))?
        }
    };
    let historical: Option<Arc<dyn HistoricalDataProvider>> = match config.historical.value {
        HistoricalChoice::Synthetic => {
            let adapter = SyntheticHistoryAdapter::new();
            Some(Arc::new(adapter.map_err(failed(HISTORICAL_DATA_PROVIDER))?))
        }
        HistoricalChoice::Off => None,
    };
    let live: Option<Arc<dyn LiveMarketDataProvider>> = match config.live.value {
        LiveChoice::Simulated => {
            let adapter = SimulatedLiveAdapter::new();
            Some(Arc::new(
                adapter.map_err(failed(LIVE_MARKET_DATA_PROVIDER))?,
            ))
        }
        LiveChoice::Off => None,
    };
    let execution = match config.execution.value {
        ExecutionChoice::Paper => {
            PaperExecutionAdapter::new().map_err(failed(EXECUTION_PROVIDER))?
        }
    };
    let account = match config.account.value {
        AccountChoice::Virtual => VirtualAccountAdapter,
    };
    Ok(Providers {
        instruments: Arc::new(instruments),
        historical,
        live,
        execution: Arc::new(execution),
        account: Arc::new(account),
    })
}

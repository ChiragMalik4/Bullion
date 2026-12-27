//! The composition root: the only place that names concrete adapters.
//!
//! A new adapter needs a value in `config` and an arm here. The matches have no wildcard,
//! so the compiler points at whatever is missing.

use std::sync::Arc;

use application::ports::{Clock, HistoricalDataProvider, IdGenerator, LiveMarketDataProvider};
use application::{
    ApprovalError, ApprovedProviders, DataModeViolation, Providers, ReadinessService,
    RequestIdService,
};
use domain::DomainError;
use infrastructure::{
    AccountLimits, DatabaseAccess, LocalInstrumentAdapter, PaperExecutionAdapter,
    SimulatedLiveAdapter, SyntheticHistoryAdapter, SystemClock, UuidV7Generator,
    VirtualAccountAdapter,
};
pub use infrastructure::{Database, DatabaseError};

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
    /// PostgreSQL cannot be used, or not with its schema.
    Database(DatabaseError),
}

impl From<DatabaseError> for CompositionError {
    fn from(error: DatabaseError) -> Self {
        Self::Database(error)
    }
}

/// The services of a running server. The ports behind them stay hidden.
pub struct Services {
    pub readiness: Arc<ReadinessService>,
    pub request_ids: RequestIdService,
    /// For watching and closing it, not for handlers.
    pub database: Database,
}

/// Connects to the database and checks it, makes the configured adapters, has them approved
/// and gives them to the services. The order is part of ADR-0009.
pub async fn compose(config: &Config) -> Result<Services, CompositionError> {
    let mode = config.mode.value;
    let database = Database::connect(DatabaseAccess {
        port: config.database.port.value,
        name: &config.database.name.value,
        password: config.database.password.reveal(),
    })
    .await?;
    database.check_schema().await?;
    let recorded = database.recorded_mode().await?;
    let clock = Arc::new(SystemClock);
    let ids = Arc::new(UuidV7Generator);
    let providers = providers(config, &database, ids.clone(), clock.clone())?;
    let approved =
        ApprovedProviders::approve(providers, mode, recorded).map_err(CompositionError::Refused)?;
    if recorded.is_none() {
        let recorded = database.record_mode(mode, clock.now()).await?;
        // Another server was faster, and has the other mode.
        if recorded != mode {
            let violation = DataModeViolation::OtherDatabaseMode(recorded);
            let refused = ApprovalError::DataMode(vec![violation]);
            return Err(CompositionError::Refused(refused));
        }
    }
    Ok(Services {
        database,
        readiness: Arc::new(ReadinessService::new(Arc::new(approved))),
        request_ids: RequestIdService::new(ids),
    })
}

fn providers(
    config: &Config,
    database: &Database,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
) -> Result<Providers, CompositionError> {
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
        AccountChoice::Virtual => {
            let accounts = database.accounts(AccountLimits::default());
            VirtualAccountAdapter::new(Arc::new(accounts), ids, clock)
        }
    };
    Ok(Providers {
        instruments: Arc::new(instruments),
        historical,
        live,
        execution: Arc::new(execution),
        account: Arc::new(account),
    })
}

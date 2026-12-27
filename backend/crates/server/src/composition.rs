//! The composition root: the only place that names concrete adapters.
//!
//! A new adapter needs a value in `config` and an arm here. The matches have no wildcard,
//! so the compiler points at whatever is missing.

use std::sync::Arc;

use application::ports::{
    AccessTokens, Clock, CodeHasher, EmailSender, HistoricalDataProvider, IdGenerator,
    LiveMarketDataProvider, PasswordHasher, PasswordHasherError, SecretGenerator,
};
use application::{
    ApprovalError, ApprovedProviders, DataModeViolation, Providers, RateLimiter, ReadinessService,
    RequestIdService,
};
use domain::DomainError;
use infrastructure::{
    AccessTokenKeyError, AccountLimits, Argon2PasswordHasher, DatabaseAccess, Ed25519AccessTokens,
    HmacCodeHasher, KeyProblem, LocalInstrumentAdapter, PaperExecutionAdapter,
    SimulatedLiveAdapter, SyntheticHistoryAdapter, SystemClock, SystemMonotonicClock,
    SystemSecrets, UuidV7Generator, VirtualAccountAdapter,
};
pub use infrastructure::{Database, DatabaseError};

use crate::config::{
    ACCESS_TOKEN_EXTRA_PUBLIC_KEYS, ACCESS_TOKEN_SIGNING_KEY, AccountChoice, Config,
    EMAIL_CODE_HMAC_KEY, EXECUTION_PROVIDER, EXTRA_KEYS_FORM, EmailChoice, ExecutionChoice,
    HISTORICAL_DATA_PROVIDER, HistoricalChoice, INSTRUMENT_PROVIDER, InstrumentChoice, KEY_FORM,
    KeySettings, LIVE_MARKET_DATA_PROVIDER, LiveChoice,
};
use crate::settings::{Problem, Secret, SettingError};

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
    /// Settings whose values are valid by themselves, but cannot be used.
    Settings(Vec<SettingError>),
    PasswordHasher(PasswordHasherError),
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
    #[expect(
        dead_code,
        reason = "registration (M4 of Phase 3) is the first to use it"
    )]
    pub security: Security,
    /// For watching and closing it, not for handlers.
    pub database: Database,
}

/// What the services of the coming milestones need. Made at every start, so that an unusable
/// key is noticed at once.
#[expect(
    dead_code,
    reason = "registration (M4 of Phase 3) is the first to use it"
)]
pub struct Security {
    pub passwords: Arc<dyn PasswordHasher>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub limiter: Arc<RateLimiter>,
    /// `None` without the key. M4 makes it required.
    pub tokens: Option<Arc<dyn AccessTokens>>,
    /// `None` without the key. M6 makes it required.
    pub codes: Option<Arc<dyn CodeHasher>>,
    pub emails: Option<Arc<dyn EmailSender>>,
}

/// Connects to the database and checks it, makes the configured adapters, has them approved
/// and gives them to the services. The order is part of ADR-0009.
pub async fn compose(config: &Config) -> Result<Services, CompositionError> {
    let clock = Arc::new(SystemClock);
    let ids = Arc::new(UuidV7Generator);
    let security = security(config, clock.clone(), ids.clone()).await?;
    let mode = config.mode.value;
    let database = Database::connect(DatabaseAccess {
        port: config.database.port.value,
        name: &config.database.name.value,
        password: config.database.password.reveal(),
    })
    .await?;
    database.check_schema().await?;
    let recorded = database.recorded_mode().await?;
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
        security,
    })
}

async fn security(
    config: &Config,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
) -> Result<Security, CompositionError> {
    let (tokens, codes) = keys(&config.keys, clock).map_err(CompositionError::Settings)?;
    let emails = emails(config, ids)?;
    let passwords = Argon2PasswordHasher::start().await;
    Ok(Security {
        passwords: Arc::new(passwords.map_err(CompositionError::PasswordHasher)?),
        secrets: Arc::new(SystemSecrets),
        limiter: Arc::new(RateLimiter::new(Arc::new(SystemMonotonicClock::start()))),
        tokens,
        codes,
        emails,
    })
}

type Keyed = (Option<Arc<dyn AccessTokens>>, Option<Arc<dyn CodeHasher>>);

/// Makes the adapters that need a key, and reports every key that cannot be used.
fn keys(keys: &KeySettings, clock: Arc<dyn Clock>) -> Result<Keyed, Vec<SettingError>> {
    let mut errors = Vec::new();
    let mut report = |setting, problem, accepted: &str| {
        errors.push(SettingError {
            setting,
            problem,
            accepted: accepted.to_owned(),
        });
    };
    let mut tokens: Option<Arc<dyn AccessTokens>> = None;
    let extra = keys.extra_public.as_ref().map(Secret::reveal);
    if let Some(signing) = &keys.signing {
        match Ed25519AccessTokens::new(signing.reveal(), extra, clock) {
            Ok(adapter) => tokens = Some(Arc::new(adapter)),
            Err(AccessTokenKeyError::Signing(problem)) => {
                report(ACCESS_TOKEN_SIGNING_KEY, refusal(problem), KEY_FORM);
            }
            Err(AccessTokenKeyError::Extra(problem)) => {
                let setting = ACCESS_TOKEN_EXTRA_PUBLIC_KEYS;
                report(setting, refusal(problem), EXTRA_KEYS_FORM);
            }
        }
    } else if extra.is_some() {
        let problem = Problem::Refused("set without ACCESS_TOKEN_SIGNING_KEY");
        report(ACCESS_TOKEN_EXTRA_PUBLIC_KEYS, problem, EXTRA_KEYS_FORM);
    }
    let mut codes: Option<Arc<dyn CodeHasher>> = None;
    if let Some(key) = &keys.codes {
        // A key has one written form, so equal keys are equal texts.
        if keys.signing.as_ref() == Some(key) {
            let problem = Problem::Refused("the same key as ACCESS_TOKEN_SIGNING_KEY");
            report(EMAIL_CODE_HMAC_KEY, problem, KEY_FORM);
        } else {
            match HmacCodeHasher::new(key.reveal()) {
                Ok(adapter) => codes = Some(Arc::new(adapter)),
                Err(problem) => report(EMAIL_CODE_HMAC_KEY, refusal(problem), KEY_FORM),
            }
        }
    }
    if errors.is_empty() {
        Ok((tokens, codes))
    } else {
        Err(errors)
    }
}

const fn refusal(problem: KeyProblem) -> Problem {
    Problem::Refused(match problem {
        KeyProblem::Format => "not in the expected form",
        KeyProblem::NotSecret => "published or not random",
        KeyProblem::ValidTooLong => "valid for too long",
        KeyProblem::Repeated => "a key is listed twice, or is that of this server",
    })
}

#[cfg_attr(
    not(feature = "dev-email"),
    expect(
        clippy::unnecessary_wraps,
        unused_variables,
        reason = "only the development adapter needs them"
    )
)]
fn emails(
    config: &Config,
    ids: Arc<dyn IdGenerator>,
) -> Result<Option<Arc<dyn EmailSender>>, CompositionError> {
    match config.email.value {
        EmailChoice::Off => Ok(None),
        #[cfg(feature = "dev-email")]
        EmailChoice::DevFile => dev_emails(config, ids).map(Some),
    }
}

/// The last safeguard against codes in the files of a public server, if somebody deployed a
/// debug build: the adapter works only if no other computer can reach the server.
#[cfg(feature = "dev-email")]
fn dev_emails(
    config: &Config,
    ids: Arc<dyn IdGenerator>,
) -> Result<Arc<dyn EmailSender>, CompositionError> {
    use crate::config::{EMAIL_SENDER, HTTP_BIND_ADDR};

    /// In the repository, where Git ignores it.
    const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../dev-mail");

    let error = |setting, why, accepted: &str| {
        CompositionError::Settings(vec![SettingError {
            setting,
            problem: Problem::Refused(why),
            accepted: accepted.to_owned(),
        }])
    };
    if !config.http_bind_addr.value.ip().is_loopback() {
        let why = "other computers could reach the server";
        let accepted = "127.0.0.1 or [::1] with a port, because of EMAIL_SENDER=dev-file";
        return Err(error(HTTP_BIND_ADDR, why, accepted));
    }
    let sender = infrastructure::DevFileEmailSender::new(FOLDER.as_ref(), ids);
    let sender = sender.map_err(|_| {
        let why = "the folder dev-mail cannot be created";
        error(
            EMAIL_SENDER,
            why,
            "none, or dev-file with a writable folder",
        )
    })?;
    Ok(Arc::new(sender))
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

//! The composition root: the only place that names concrete adapters.
//!
//! A new adapter needs a value in `config` and an arm here. The matches have no wildcard,
//! so the compiler points at whatever is missing.

use std::sync::Arc;

use api::AppServices;
use application::ports::{
    AccessTokens, Clock, CodeHasher, EmailSender, HistoricalDataProvider, IdGenerator,
    LiveMarketDataProvider, PasswordHasherError,
};
use application::{
    ApprovalError, ApprovedProviders, AuthenticationService, CleanUpService, CodePorts,
    DataModeViolation, DeletionPorts, EmailVerificationService, LoginPorts, LoginService,
    PasswordResetService, ProfileService, Providers, RateLimiter, ReadinessService,
    RegistrationPorts, RegistrationService, RequestIdService, ResetPorts, SessionPorts,
    SessionService, UserDeletionService, VerificationPorts,
};
use domain::DomainError;
use infrastructure::{
    AccessTokenKeyError, AccountLimits, Argon2PasswordHasher, DatabaseAccess, Ed25519AccessTokens,
    HmacCodeHasher, KeyProblem, LocalInstrumentAdapter, PaperExecutionAdapter,
    SimulatedLiveAdapter, SyntheticHistoryAdapter, SystemClock, SystemMonotonicClock,
    SystemSecrets, TokioPause, UuidV7Generator, VirtualAccountAdapter,
};
pub use infrastructure::{Database, DatabaseError, TokioBackground};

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
    pub app: AppServices,
    /// For ending it, not for handlers.
    pub background: TokioBackground,
    /// For the loop of the server, not for handlers.
    pub clean_up: CleanUpService,
    /// For watching and closing it, not for handlers.
    pub database: Database,
}

/// Connects to the database and checks it, makes the configured adapters, has them approved
/// and gives them to the services. The order is part of ADR-0009.
pub async fn compose(config: &Config) -> Result<Services, CompositionError> {
    let clock = Arc::new(SystemClock);
    let ids = Arc::new(UuidV7Generator);
    let keys = keys(&config.keys, clock.clone()).map_err(CompositionError::Settings)?;
    let background = TokioBackground::default();
    let codes = CodePorts {
        hasher: keys.codes,
        secrets: Arc::new(SystemSecrets),
        ids: ids.clone(),
        sender: emails(config, ids.clone())?,
        background: Arc::new(background.clone()),
    };
    let passwords = Argon2PasswordHasher::start().await;
    let passwords = Arc::new(passwords.map_err(CompositionError::PasswordHasher)?);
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
    let registration = RegistrationPorts {
        transactions: Arc::new(database.accounts(AccountLimits::default())),
        passwords: passwords.clone(),
        tokens: keys.tokens.clone(),
        secrets: Arc::new(SystemSecrets),
        ids: ids.clone(),
        clock: clock.clone(),
        codes: codes.clone(),
    };
    let sessions = Arc::new(database.sessions(AccountLimits::default()));
    let logins = LoginPorts {
        credentials: Arc::new(database.credentials()),
        sessions: sessions.clone(),
        passwords: passwords.clone(),
        tokens: keys.tokens.clone(),
        secrets: Arc::new(SystemSecrets),
        ids: ids.clone(),
        clock: clock.clone(),
        pause: Arc::new(TokioPause),
    };
    let sessions = SessionPorts {
        store: sessions.clone(),
        reader: sessions,
        tokens: keys.tokens.clone(),
        secrets: Arc::new(SystemSecrets),
        ids: ids.clone(),
        clock: clock.clone(),
    };
    let deletion = DeletionPorts {
        credentials: Arc::new(database.own_credentials()),
        deletion: Arc::new(database.user_deletion(AccountLimits::default())),
        ids: ids.clone(),
        clock: clock.clone(),
    };
    let stored_codes = Arc::new(database.codes(AccountLimits::default()));
    let verification = VerificationPorts {
        store: stored_codes.clone(),
        codes: codes.clone(),
        clock: clock.clone(),
    };
    let resets = ResetPorts {
        store: stored_codes,
        passwords,
        codes,
        clock,
    };
    let clean_up = CleanUpService::new(
        Arc::new(database.clean_up(AccountLimits::default())),
        Arc::new(SystemMonotonicClock::start()),
    );
    // One for all: every login and reset also counts as a request.
    let limiter = Arc::new(RateLimiter::new(Arc::new(SystemMonotonicClock::start())));
    let logins = LoginService::new(limiter.clone(), logins);
    let app = AppServices {
        registration: RegistrationService::new(&approved, registration),
        profiles: ProfileService::new(Arc::new(database.users())),
        authentication: AuthenticationService::new(keys.tokens, limiter.clone()),
        deletions: UserDeletionService::new(&logins, deletion),
        logins,
        sessions: SessionService::new(sessions),
        verification: EmailVerificationService::new(verification),
        resets: PasswordResetService::new(limiter, resets),
        readiness: Arc::new(ReadinessService::new(Arc::new(approved))),
        request_ids: RequestIdService::new(ids),
    };
    Ok(Services {
        app,
        background,
        clean_up,
        database,
    })
}

struct Keyed {
    tokens: Arc<dyn AccessTokens>,
    codes: Arc<dyn CodeHasher>,
}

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
    match Ed25519AccessTokens::new(keys.signing.reveal(), extra, clock) {
        Ok(adapter) => tokens = Some(Arc::new(adapter)),
        Err(AccessTokenKeyError::Signing(problem)) => {
            report(ACCESS_TOKEN_SIGNING_KEY, refusal(problem), KEY_FORM);
        }
        Err(AccessTokenKeyError::Extra(problem)) => {
            let setting = ACCESS_TOKEN_EXTRA_PUBLIC_KEYS;
            report(setting, refusal(problem), EXTRA_KEYS_FORM);
        }
    }
    let mut codes: Option<Arc<dyn CodeHasher>> = None;
    // A key has one written form, so equal keys are equal texts.
    if keys.signing == keys.codes {
        let problem = Problem::Refused("the same key as ACCESS_TOKEN_SIGNING_KEY");
        report(EMAIL_CODE_HMAC_KEY, problem, KEY_FORM);
    } else {
        match HmacCodeHasher::new(keys.codes.reveal()) {
            Ok(adapter) => codes = Some(Arc::new(adapter)),
            Err(problem) => report(EMAIL_CODE_HMAC_KEY, refusal(problem), KEY_FORM),
        }
    }
    match (tokens, codes) {
        (Some(tokens), Some(codes)) if errors.is_empty() => Ok(Keyed { tokens, codes }),
        _ => Err(errors),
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

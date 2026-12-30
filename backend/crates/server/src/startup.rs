//! From the environment to services that are ready to run, and what the operator reads
//! about it.

use std::fmt;
use std::io;
use std::net::SocketAddr;

use api::{feature_name, reason_name};
use application::{
    ApprovalError, DataKind, DataModeViolation, FeatureReport, FeatureStatus, Feed,
    UnavailableReason,
};
use tracing::info;

use crate::composition::DatabaseError;
use crate::composition::{self, CompositionError, Services};
use crate::config::{
    ACCESS_TOKEN_EXTRA_PUBLIC_KEYS, ACCESS_TOKEN_SIGNING_KEY, ACCOUNT_PROVIDER, Choice, Config,
    DATABASE_PASSWORD, EMAIL_CODE_HMAC_KEY, EMAIL_SENDER, EXECUTION_PROVIDER,
    HISTORICAL_DATA_PROVIDER, HTTP_BIND_ADDR, INSTRUMENT_PROVIDER, LIVE_MARKET_DATA_PROVIDER,
    LOG_FORMAT, LOG_LEVEL, LogFormat, MARKET_DATA_MODE,
};
use crate::settings::{DATABASE_NAME, DATABASE_PORT, Secret, Setting, SettingError};

/// Everything between the settings and the first request. Any error stops the start:
/// nothing is replaced by a default or by another provider.
pub async fn prepare(config: Config) -> Result<Prepared, StartupError> {
    let services = match composition::compose(&config).await {
        Ok(services) => services,
        Err(error) => return Err(StartupError::Composition(Box::new(config), error)),
    };
    let features = services.app.readiness.check().features;
    let summary = Summary {
        config: config.clone(),
        features,
    };
    Ok(Prepared {
        config,
        services,
        summary,
    })
}

/// Passed every check except for the address.
pub struct Prepared {
    pub config: Config,
    pub services: Services,
    pub summary: Summary,
}

/// What was configured and what works.
#[derive(Debug)]
pub struct Summary {
    config: Config,
    features: FeatureReport,
}

impl Summary {
    /// Tells the operator, as text or as one log line with the same facts. In the JSON
    /// format, standard output contains nothing but JSON.
    pub fn announce(&self) {
        match self.config.log_format.value {
            LogFormat::Text => println!("{self}\n"),
            LogFormat::Json => {
                let settings = settings(&self.config).map(|(name, value, is_default)| {
                    let source = if is_default { " (default)" } else { "" };
                    format!("{name}={value}{source}")
                });
                let features = self.features.entries().map(|(feature, status)| {
                    let state = match status {
                        FeatureStatus::Available => "AVAILABLE",
                        FeatureStatus::Unavailable(reason) => reason_name(reason),
                    };
                    format!("{}={state}", feature_name(feature))
                });
                info!(
                    settings = settings.join(", "),
                    features = features.join(", "),
                    "startup checks passed"
                );
            }
        }
    }
}

#[derive(Debug)]
pub enum StartupError {
    Settings(Vec<SettingError>),
    Composition(Box<Config>, CompositionError),
    /// The address cannot be used.
    Bind(SocketAddr, io::ErrorKind),
    /// The operating system refused something the server needs.
    System(io::ErrorKind),
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Bullion: the startup checks passed.\n\nSettings")?;
        for (name, value, is_default) in settings(&self.config) {
            let source = if is_default { "default" } else { "set" };
            writeln!(f, "  {name:<30} {value:<16} {source}")?;
        }
        write!(f, "\nFeatures")?;
        for (feature, status) in self.features.entries() {
            let name = feature_name(feature);
            match status {
                FeatureStatus::Available => write!(f, "\n  {name:<26} available")?,
                FeatureStatus::Unavailable(reason) => {
                    write!(f, "\n  {name:<26} unavailable: {}", reason_name(reason))?;
                    if reason == UnavailableReason::NotImplemented {
                        write!(f, " (the provider is only a placeholder)")?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bullion cannot start: ")?;
        match self {
            Self::Settings(errors) | Self::Composition(_, CompositionError::Settings(errors)) => {
                write!(f, "some settings are not valid.")?;
                errors
                    .iter()
                    .try_for_each(|error| write!(f, "\n  - {error}"))
            }
            Self::Composition(config, CompositionError::Refused(refused)) => match refused {
                ApprovalError::DataMode(violations) => {
                    let mode = config.mode.value.name();
                    write!(f, "the providers do not fit {MARKET_DATA_MODE}={mode}.")?;
                    violations.iter().try_for_each(|violation| {
                        write!(f, "\n  - {}", describe_violation(config, *violation))
                    })
                }
                ApprovalError::NoBidAndAsk => {
                    let live = feed(config, Feed::Live);
                    write!(
                        f,
                        "{live} has no best bid and ask, which paper trading needs."
                    )
                }
            },
            Self::Composition(_, CompositionError::Adapter(setting, error)) => {
                write!(f, "the provider of {setting} cannot be used: {error}")
            }
            Self::Composition(_, CompositionError::PasswordHasher(error)) => {
                write!(f, "passwords cannot be hashed: {error}.")
            }
            Self::Composition(config, CompositionError::Database(error)) => {
                let database = &config.database;
                let (name, port) = (&database.name.value, database.port.value);
                write!(
                    f,
                    "the database {name} on port {port} cannot be used: {error}."
                )?;
                if let DatabaseError::Schema(_) = error {
                    write!(f, "\nThe server needs exactly its own migrations.")?;
                    write!(f, " `npm run db:migrate` applies missing ones.")?;
                }
                Ok(())
            }
            Self::Bind(address, kind) => {
                write!(f, "{HTTP_BIND_ADDR}={address} cannot be used: {kind}.")
            }
            Self::System(kind) => write!(f, "the operating system refused: {kind}."),
        }
    }
}

/// Never a password or a key, only whether there is one.
fn settings(config: &Config) -> [(&'static str, String, bool); 16] {
    fn choice<T: Choice>(name: &'static str, s: Setting<T>) -> (&'static str, String, bool) {
        (name, s.value.name().to_owned(), s.is_default)
    }
    fn secret(name: &'static str, secret: Option<&Secret>) -> (&'static str, String, bool) {
        let shown = secret.map_or("(not set)", |_| "(hidden)");
        (name, shown.to_owned(), secret.is_none())
    }
    let keys = &config.keys;
    let address = config.http_bind_addr;
    let database = &config.database;
    let (port, name) = (database.port, &database.name);
    [
        choice(MARKET_DATA_MODE, config.mode),
        choice(INSTRUMENT_PROVIDER, config.instruments),
        choice(HISTORICAL_DATA_PROVIDER, config.historical),
        choice(LIVE_MARKET_DATA_PROVIDER, config.live),
        choice(EXECUTION_PROVIDER, config.execution),
        choice(ACCOUNT_PROVIDER, config.account),
        (DATABASE_PORT, port.value.to_string(), port.is_default),
        (DATABASE_NAME, name.value.clone(), name.is_default),
        secret(DATABASE_PASSWORD, Some(&database.password)),
        choice(EMAIL_SENDER, config.email),
        secret(ACCESS_TOKEN_SIGNING_KEY, Some(&keys.signing)),
        secret(ACCESS_TOKEN_EXTRA_PUBLIC_KEYS, keys.extra_public.as_ref()),
        secret(EMAIL_CODE_HMAC_KEY, Some(&keys.codes)),
        (
            HTTP_BIND_ADDR,
            address.value.to_string(),
            address.is_default,
        ),
        choice(LOG_LEVEL, config.log_level),
        choice(LOG_FORMAT, config.log_format),
    ]
}

/// The setting of a feed with its value, as the operator would write it.
fn feed(config: &Config, feed: Feed) -> String {
    match feed {
        Feed::Historical => {
            let value = config.historical.value.name();
            format!("{HISTORICAL_DATA_PROVIDER}={value}")
        }
        Feed::Live => {
            let value = config.live.value.name();
            format!("{LIVE_MARKET_DATA_PROVIDER}={value}")
        }
    }
}

fn describe_violation(config: &Config, violation: DataModeViolation) -> String {
    match violation {
        DataModeViolation::NoMarketData => {
            let (past, live) = (feed(config, Feed::Historical), feed(config, Feed::Live));
            format!("{past} and {live}: there would be no market data at all")
        }
        DataModeViolation::FeedOffInSimulatedMode(off) => {
            format!("{} is accepted only in real mode", feed(config, off))
        }
        DataModeViolation::WrongKind(from, kind) => {
            let kind = match kind {
                DataKind::Simulated => "simulated",
                DataKind::Real => "real",
            };
            format!("{} supplies {kind} data", feed(config, from))
        }
        DataModeViolation::OtherDatabaseMode(mode) => {
            format!("the database was created for {} data", mode.name())
        }
    }
}

#[cfg(test)]
mod tests {
    use application::MarketDataMode;
    use domain::DomainError;

    use super::*;

    /// Refusals that no configuration can cause until a real provider exists.
    #[test]
    fn refusals_of_later_phases_have_a_clear_message() {
        let message = |error| {
            let required = [
                DATABASE_PASSWORD,
                ACCESS_TOKEN_SIGNING_KEY,
                EMAIL_CODE_HMAC_KEY,
            ];
            let set = |name: &str| required.contains(&name).then(|| "secret".into());
            let config = Config::load(set).unwrap();
            StartupError::Composition(Box::new(config), error).to_string()
        };
        let refused = |error| message(CompositionError::Refused(error));
        let violations = vec![
            DataModeViolation::WrongKind(Feed::Live, DataKind::Real),
            DataModeViolation::OtherDatabaseMode(MarketDataMode::Real),
        ];
        assert_eq!(
            refused(ApprovalError::DataMode(violations)),
            "Bullion cannot start: the providers do not fit MARKET_DATA_MODE=simulated.\n  \
             - LIVE_MARKET_DATA_PROVIDER=simulated supplies real data\n  \
             - the database was created for real data"
        );
        assert_eq!(
            refused(ApprovalError::NoBidAndAsk),
            "Bullion cannot start: LIVE_MARKET_DATA_PROVIDER=simulated has no best bid and ask, \
             which paper trading needs."
        );
        let kind = "ProviderCode";
        let error =
            CompositionError::Adapter(EXECUTION_PROVIDER, DomainError::InvalidText { kind });
        let expected = "Bullion cannot start: the provider of EXECUTION_PROVIDER cannot be used: ";
        assert!(message(error).starts_with(expected));
    }
}

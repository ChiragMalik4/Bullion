//! From the environment to approved providers, and what the operator reads about it.

use std::ffi::OsString;
use std::fmt;

use application::{
    ApprovalError, DataKind, DataModeViolation, Feature, FeatureReport, FeatureStatus, Feed,
    UnavailableReason,
};

use crate::composition::{self, CompositionError};
use crate::config::{
    ACCOUNT_PROVIDER, Choice, Config, EXECUTION_PROVIDER, HISTORICAL_DATA_PROVIDER, HTTP_BIND_ADDR,
    INSTRUMENT_PROVIDER, LIVE_MARKET_DATA_PROVIDER, LOG_FORMAT, LOG_LEVEL, MARKET_DATA_MODE,
    Setting, SettingError,
};

/// Everything before the server could serve anything. Any error stops the start: nothing
/// is replaced by a default or by another provider.
pub fn prepare(read: impl Fn(&str) -> Option<OsString>) -> Result<Summary, StartupError> {
    let config = Config::load(read).map_err(StartupError::Settings)?;
    let approved = composition::compose(&config)
        .map_err(|error| StartupError::Composition(Box::new(config), error))?;
    let features = approved.feature_report();
    Ok(Summary { config, features })
}

/// What was configured and what works.
#[derive(Debug)]
pub struct Summary {
    config: Config,
    features: FeatureReport,
}

#[derive(Debug)]
pub enum StartupError {
    Settings(Vec<SettingError>),
    Composition(Box<Config>, CompositionError),
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Bullion: the startup checks passed.\n\nSettings")?;
        for (name, value, is_default) in settings(&self.config) {
            let source = if is_default { "default" } else { "set" };
            writeln!(f, "  {name:<26} {value:<16} {source}")?;
        }
        writeln!(f, "\nFeatures")?;
        for (feature, status) in self.features.entries() {
            writeln!(f, "  {:<26} {}", feature_name(feature), describe(status))?;
        }
        write!(
            f,
            "\nThere is no HTTP server yet, so nothing is served. {HTTP_BIND_ADDR}, {LOG_LEVEL} and \
             {LOG_FORMAT} were checked but have no effect."
        )
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bullion cannot start: ")?;
        match self {
            Self::Settings(errors) => {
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
        }
    }
}

fn settings(config: &Config) -> [(&'static str, String, bool); 9] {
    fn choice<T: Choice>(name: &'static str, s: Setting<T>) -> (&'static str, String, bool) {
        (name, s.value.name().to_owned(), s.is_default)
    }
    let address = config.http_bind_addr;
    [
        choice(MARKET_DATA_MODE, config.mode),
        choice(INSTRUMENT_PROVIDER, config.instruments),
        choice(HISTORICAL_DATA_PROVIDER, config.historical),
        choice(LIVE_MARKET_DATA_PROVIDER, config.live),
        choice(EXECUTION_PROVIDER, config.execution),
        choice(ACCOUNT_PROVIDER, config.account),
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

/// The names of `API_SPECIFICATION` §5.1.
const fn feature_name(feature: Feature) -> &'static str {
    match feature {
        Feature::Instruments => "INSTRUMENTS",
        Feature::HistoricalData => "HISTORICAL_DATA",
        Feature::LiveQuotes => "LIVE_QUOTES",
        Feature::MarketDepth => "MARKET_DEPTH",
        Feature::Trading => "TRADING",
    }
}

const fn describe(status: FeatureStatus) -> &'static str {
    match status {
        FeatureStatus::Available => "available",
        FeatureStatus::Unavailable(reason) => match reason {
            UnavailableReason::NotImplemented => {
                "unavailable: NOT_IMPLEMENTED (the provider is only a placeholder)"
            }
            UnavailableReason::Disabled => "unavailable: DISABLED",
            UnavailableReason::NotSupported => "unavailable: NOT_SUPPORTED",
            UnavailableReason::Starting => "unavailable: STARTING",
            UnavailableReason::DependencyUnavailable => "unavailable: DEPENDENCY_UNAVAILABLE",
        },
    }
}

#[cfg(test)]
mod tests {
    use application::MarketDataMode;
    use domain::DomainError;

    use super::*;

    /// Refusals that no configuration can cause until a real provider or a database exists.
    #[test]
    fn refusals_of_later_phases_have_a_clear_message() {
        let message = |error| {
            let config = Config::load(|_| None).unwrap();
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

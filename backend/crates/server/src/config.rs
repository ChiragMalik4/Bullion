//! The settings, read from environment variables (`ARCHITECTURE` §7.1).
//!
//! Only a variable that is not set gets its default. Anything else must be an accepted
//! value, exactly as written: nothing is trimmed, corrected or replaced. All problems are
//! reported together, and never with the value, which may be a misplaced secret.

use std::ffi::OsString;
use std::fmt;
use std::net::SocketAddr;

use application::MarketDataMode;

pub const MARKET_DATA_MODE: &str = "MARKET_DATA_MODE";
pub const INSTRUMENT_PROVIDER: &str = "INSTRUMENT_PROVIDER";
pub const HISTORICAL_DATA_PROVIDER: &str = "HISTORICAL_DATA_PROVIDER";
pub const LIVE_MARKET_DATA_PROVIDER: &str = "LIVE_MARKET_DATA_PROVIDER";
pub const EXECUTION_PROVIDER: &str = "EXECUTION_PROVIDER";
pub const ACCOUNT_PROVIDER: &str = "ACCOUNT_PROVIDER";
pub const HTTP_BIND_ADDR: &str = "HTTP_BIND_ADDR";
pub const LOG_LEVEL: &str = "LOG_LEVEL";
pub const LOG_FORMAT: &str = "LOG_FORMAT";

/// A setting with a fixed list of values.
pub trait Choice: Copy + 'static {
    const ALL: &'static [Self];

    /// The value as written in the environment.
    fn name(self) -> &'static str;
}

/// Implements [`Choice`] from one list, so that a value cannot be left out of it.
macro_rules! choice {
    ($type:ident { $($variant:ident = $name:literal),+ $(,)? }) => {
        impl Choice for $type {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }
    };
}

// The providers that exist. The fakes of the tests are deliberately not among them.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentChoice {
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoricalChoice {
    Synthetic,
    /// No past candles. The data-mode policy accepts it only in real mode.
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveChoice {
    Simulated,
    /// No live data. The data-mode policy accepts it only in real mode.
    Off,
}

/// Paper only. Real trading is a separate context, never a value here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionChoice {
    Paper,
}

/// Virtual only, for the same reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountChoice {
    Virtual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Text,
    Json,
}

choice!(MarketDataMode { Simulated = "simulated", Real = "real" });
choice!(InstrumentChoice { Local = "local" });
choice!(HistoricalChoice { Synthetic = "synthetic", Off = "none" });
choice!(LiveChoice { Simulated = "simulated", Off = "none" });
choice!(ExecutionChoice { Paper = "paper" });
choice!(AccountChoice { Virtual = "virtual" });
choice!(LogLevel { Error = "error", Warn = "warn", Info = "info", Debug = "debug", Trace = "trace" });
choice!(LogFormat { Text = "text", Json = "json" });

/// A valid value, and whether it was set or is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting<T> {
    pub value: T,
    pub is_default: bool,
}

/// Every setting, valid on its own. Whether the providers fit together is decided by the
/// data-mode policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub mode: Setting<MarketDataMode>,
    pub instruments: Setting<InstrumentChoice>,
    pub historical: Setting<HistoricalChoice>,
    pub live: Setting<LiveChoice>,
    pub execution: Setting<ExecutionChoice>,
    pub account: Setting<AccountChoice>,
    pub http_bind_addr: Setting<SocketAddr>,
    pub log_level: Setting<LogLevel>,
    pub log_format: Setting<LogFormat>,
}

/// One setting that cannot be used. Does not contain the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingError {
    pub setting: &'static str,
    pub problem: Problem,
    /// What would be accepted, in words.
    pub accepted: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Empty,
    NotUnicode,
    Unknown,
}

impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let problem = match self.problem {
            Problem::Empty => "set, but empty",
            Problem::NotUnicode => "not valid text",
            Problem::Unknown => "unknown value",
        };
        let Self {
            setting, accepted, ..
        } = self;
        write!(f, "{setting}: {problem}. Accepted: {accepted}")
    }
}

impl Config {
    /// `read` returns the value of an environment variable, or `None` if it is not set.
    pub fn load(read: impl Fn(&str) -> Option<OsString>) -> Result<Self, Vec<SettingError>> {
        let mut reader = Reader {
            read,
            errors: Vec::new(),
        };
        let mode = reader.choice(MARKET_DATA_MODE, MarketDataMode::Simulated);
        let instruments = reader.choice(INSTRUMENT_PROVIDER, InstrumentChoice::Local);
        let historical = reader.choice(HISTORICAL_DATA_PROVIDER, HistoricalChoice::Synthetic);
        let live = reader.choice(LIVE_MARKET_DATA_PROVIDER, LiveChoice::Simulated);
        let execution = reader.choice(EXECUTION_PROVIDER, ExecutionChoice::Paper);
        let account = reader.choice(ACCOUNT_PROVIDER, AccountChoice::Virtual);
        let http_bind_addr = reader.address(HTTP_BIND_ADDR, ([127, 0, 0, 1], 8080).into());
        let log_level = reader.choice(LOG_LEVEL, LogLevel::Info);
        let log_format = reader.choice(LOG_FORMAT, LogFormat::Text);

        // An error leaves its setting empty, so no replacement value can slip through.
        let config = || {
            Some(Self {
                mode: mode?,
                instruments: instruments?,
                historical: historical?,
                live: live?,
                execution: execution?,
                account: account?,
                http_bind_addr: http_bind_addr?,
                log_level: log_level?,
                log_format: log_format?,
            })
        };
        config().ok_or(reader.errors)
    }
}

struct Reader<R> {
    read: R,
    errors: Vec<SettingError>,
}

impl<R: Fn(&str) -> Option<OsString>> Reader<R> {
    fn choice<T: Choice>(&mut self, setting: &'static str, default: T) -> Option<Setting<T>> {
        let names: Vec<_> = T::ALL.iter().map(|choice| choice.name()).collect();
        self.setting(setting, default, &names.join(", "), |text| {
            T::ALL.iter().copied().find(|choice| choice.name() == text)
        })
    }

    fn address(
        &mut self,
        setting: &'static str,
        default: SocketAddr,
    ) -> Option<Setting<SocketAddr>> {
        let accepted = "an IP address with a port, such as 127.0.0.1:8080";
        self.setting(setting, default, accepted, |text| text.parse().ok())
    }

    fn setting<T>(
        &mut self,
        setting: &'static str,
        default: T,
        accepted: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<Setting<T>> {
        let Some(raw) = (self.read)(setting) else {
            return Some(Setting {
                value: default,
                is_default: true,
            });
        };
        let parsed = match raw.to_str() {
            None => Err(Problem::NotUnicode),
            Some("") => Err(Problem::Empty),
            Some(text) => parse(text).ok_or(Problem::Unknown),
        };
        match parsed {
            Ok(value) => Some(Setting {
                value,
                is_default: false,
            }),
            Err(problem) => {
                self.errors.push(SettingError {
                    setting,
                    problem,
                    accepted: accepted.to_owned(),
                });
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: [&str; 9] = [
        MARKET_DATA_MODE,
        INSTRUMENT_PROVIDER,
        HISTORICAL_DATA_PROVIDER,
        LIVE_MARKET_DATA_PROVIDER,
        EXECUTION_PROVIDER,
        ACCOUNT_PROVIDER,
        HTTP_BIND_ADDR,
        LOG_LEVEL,
        LOG_FORMAT,
    ];

    fn load(set: &[(&str, &str)]) -> Result<Config, Vec<SettingError>> {
        Config::load(|name| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.into())
        })
    }

    fn problem(setting: &str, value: &str) -> Problem {
        let errors = load(&[(setting, value)]).unwrap_err();
        assert_eq!(errors.len(), 1, "{setting}={value:?}");
        assert_eq!(errors[0].setting, setting);
        errors[0].problem
    }

    fn default<T>(value: T) -> Setting<T> {
        Setting {
            value,
            is_default: true,
        }
    }

    /// The defaults of `ARCHITECTURE` §7.1.
    #[test]
    fn unset_variables_have_the_documented_defaults() {
        let expected = Config {
            mode: default(MarketDataMode::Simulated),
            instruments: default(InstrumentChoice::Local),
            historical: default(HistoricalChoice::Synthetic),
            live: default(LiveChoice::Simulated),
            execution: default(ExecutionChoice::Paper),
            account: default(AccountChoice::Virtual),
            http_bind_addr: default("127.0.0.1:8080".parse().unwrap()),
            log_level: default(LogLevel::Info),
            log_format: default(LogFormat::Text),
        };
        assert_eq!(load(&[]), Ok(expected));
    }

    /// The complete list of accepted values. A new provider belongs here too.
    #[test]
    fn only_the_documented_values_are_accepted() {
        fn names<T: Choice>() -> Vec<&'static str> {
            T::ALL.iter().map(|choice| choice.name()).collect()
        }
        assert_eq!(names::<MarketDataMode>(), ["simulated", "real"]);
        assert_eq!(names::<InstrumentChoice>(), ["local"]);
        assert_eq!(names::<HistoricalChoice>(), ["synthetic", "none"]);
        assert_eq!(names::<LiveChoice>(), ["simulated", "none"]);
        assert_eq!(names::<ExecutionChoice>(), ["paper"]);
        assert_eq!(names::<AccountChoice>(), ["virtual"]);
        let levels = ["error", "warn", "info", "debug", "trace"];
        assert_eq!(names::<LogLevel>(), levels);
        assert_eq!(names::<LogFormat>(), ["text", "json"]);
    }

    #[test]
    fn a_set_value_is_used_and_marked_as_set() {
        let config = load(&[
            (MARKET_DATA_MODE, "real"),
            (HISTORICAL_DATA_PROVIDER, "none"),
            (LIVE_MARKET_DATA_PROVIDER, "none"),
            (HTTP_BIND_ADDR, "0.0.0.0:9000"),
            (LOG_LEVEL, "trace"),
            (LOG_FORMAT, "json"),
        ]);
        let config = config.unwrap();
        fn set<T>(value: T) -> Setting<T> {
            Setting {
                value,
                is_default: false,
            }
        }
        assert_eq!(config.mode, set(MarketDataMode::Real));
        assert_eq!(config.historical, set(HistoricalChoice::Off));
        assert_eq!(config.live, set(LiveChoice::Off));
        assert_eq!(config.http_bind_addr, set("0.0.0.0:9000".parse().unwrap()));
        assert_eq!(config.log_level, set(LogLevel::Trace));
        assert_eq!(config.log_format, set(LogFormat::Json));
        assert_eq!(config.execution, default(ExecutionChoice::Paper));

        // A value that equals the default was still set.
        let config = load(&[(EXECUTION_PROVIDER, "paper")]).unwrap();
        assert_eq!(config.execution, set(ExecutionChoice::Paper));
    }

    #[test]
    fn an_empty_value_is_not_the_default() {
        for setting in SETTINGS {
            assert_eq!(problem(setting, ""), Problem::Empty);
        }
    }

    #[test]
    fn values_are_not_corrected() {
        for (setting, valid) in [
            (MARKET_DATA_MODE, "simulated"),
            (INSTRUMENT_PROVIDER, "local"),
            (HISTORICAL_DATA_PROVIDER, "synthetic"),
            (LIVE_MARKET_DATA_PROVIDER, "none"),
            (EXECUTION_PROVIDER, "paper"),
            (ACCOUNT_PROVIDER, "virtual"),
            (LOG_LEVEL, "info"),
            (LOG_FORMAT, "json"),
        ] {
            assert!(load(&[(setting, valid)]).is_ok());
            for wrong in [
                valid.to_uppercase(),
                format!(" {valid}"),
                format!("{valid} "),
                format!("\"{valid}\""),
                format!("{valid},{valid}"),
                valid[..valid.len() - 1].to_owned(),
            ] {
                assert_eq!(problem(setting, &wrong), Problem::Unknown);
            }
        }
    }

    #[test]
    fn a_bind_address_is_an_ip_address_with_a_port() {
        for valid in ["127.0.0.1:0", "0.0.0.0:8080", "[::1]:8080"] {
            assert!(load(&[(HTTP_BIND_ADDR, valid)]).is_ok(), "{valid}");
        }
        for wrong in [
            "127.0.0.1",
            "8080",
            ":8080",
            "localhost:8080",
            "127.0.0.1:65536",
            "http://127.0.0.1:8080",
            " 127.0.0.1:8080",
        ] {
            assert_eq!(problem(HTTP_BIND_ADDR, wrong), Problem::Unknown);
        }
    }

    /// Neither the fakes of the tests nor a real broker or vendor.
    #[test]
    fn unknown_providers_are_refused() {
        for setting in [
            INSTRUMENT_PROVIDER,
            HISTORICAL_DATA_PROVIDER,
            LIVE_MARKET_DATA_PROVIDER,
            EXECUTION_PROVIDER,
            ACCOUNT_PROVIDER,
        ] {
            for unknown in [
                "vendorx",
                "real",
                "fake",
                "mock",
                "test",
                "stub",
                "memory",
                "in-memory",
                "fake-instruments",
                "fake-history",
                "fake-live",
                "fake-execution",
                "fake-account",
            ] {
                assert_eq!(problem(setting, unknown), Problem::Unknown);
            }
        }
        // Only a market-data feed can be switched off.
        for setting in [INSTRUMENT_PROVIDER, EXECUTION_PROVIDER, ACCOUNT_PROVIDER] {
            assert_eq!(problem(setting, "none"), Problem::Unknown);
        }
    }

    #[test]
    fn a_value_that_is_not_text_is_refused() {
        #[cfg(windows)]
        let raw = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800]);
        #[cfg(unix)]
        let raw = std::os::unix::ffi::OsStringExt::from_vec(vec![0xFF]);
        let raw: OsString = raw;
        for setting in SETTINGS {
            let read = |name: &str| (name == setting).then(|| raw.clone());
            let errors = Config::load(read).unwrap_err();
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].problem, Problem::NotUnicode);
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let errors = Config::load(|_| Some("nonsense".into())).unwrap_err();
        let settings: Vec<_> = errors.iter().map(|error| error.setting).collect();
        assert_eq!(settings, SETTINGS);
    }

    #[test]
    fn a_message_names_the_setting_and_the_accepted_values() {
        let errors = load(&[(LIVE_MARKET_DATA_PROVIDER, "vendorx")]).unwrap_err();
        assert_eq!(
            errors[0].to_string(),
            "LIVE_MARKET_DATA_PROVIDER: unknown value. Accepted: simulated, none"
        );
    }
}

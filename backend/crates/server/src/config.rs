//! The settings of the server (`ARCHITECTURE` §7.1). How they are read is in `settings`.

use std::ffi::OsString;
use std::net::SocketAddr;

use application::MarketDataMode;

use crate::settings::{DatabaseSettings, Reader, Secret, Setting, SettingError};

pub const MARKET_DATA_MODE: &str = "MARKET_DATA_MODE";
pub const INSTRUMENT_PROVIDER: &str = "INSTRUMENT_PROVIDER";
pub const HISTORICAL_DATA_PROVIDER: &str = "HISTORICAL_DATA_PROVIDER";
pub const LIVE_MARKET_DATA_PROVIDER: &str = "LIVE_MARKET_DATA_PROVIDER";
pub const EXECUTION_PROVIDER: &str = "EXECUTION_PROVIDER";
pub const ACCOUNT_PROVIDER: &str = "ACCOUNT_PROVIDER";
pub const DATABASE_PASSWORD: &str = "DATABASE_PASSWORD";
pub const HTTP_BIND_ADDR: &str = "HTTP_BIND_ADDR";
pub const LOG_LEVEL: &str = "LOG_LEVEL";
pub const LOG_FORMAT: &str = "LOG_FORMAT";
pub const EMAIL_SENDER: &str = "EMAIL_SENDER";
pub const ACCESS_TOKEN_SIGNING_KEY: &str = "ACCESS_TOKEN_SIGNING_KEY";
pub const ACCESS_TOKEN_EXTRA_PUBLIC_KEYS: &str = "ACCESS_TOKEN_EXTRA_PUBLIC_KEYS";
pub const EMAIL_CODE_HMAC_KEY: &str = "EMAIL_CODE_HMAC_KEY";

/// What a key in the settings looks like, for the messages about them.
pub const KEY_FORM: &str = "32 random bytes in base64url, as `npm run auth:keys` makes them";
pub const EXTRA_KEYS_FORM: &str =
    "<public key>@<end, such as 2027-01-31T12:00:00Z>, separated by commas, at most a day ahead";

/// A setting with a fixed list of values.
pub trait Choice: Copy + 'static {
    const ALL: &'static [Self];

    /// The value as written in the environment.
    fn name(self) -> &'static str;
}

/// Implements [`Choice`] from one list, so that a value cannot be left out of it.
macro_rules! choice {
    ($type:ident { $($(#[$attribute:meta])* $variant:ident = $name:literal),+ $(,)? }) => {
        impl Choice for $type {
            const ALL: &'static [Self] = &[$($(#[$attribute])* Self::$variant),+];

            fn name(self) -> &'static str {
                match self {
                    $($(#[$attribute])* Self::$variant => $name),+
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

/// No service that sends emails has been chosen yet (OQ-085).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailChoice {
    Off,
    /// Writes emails to files. Not part of a release build, where this value is as unknown as
    /// any other word.
    #[cfg(feature = "dev-email")]
    DevFile,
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
choice!(EmailChoice {
    Off = "none",
    #[cfg(feature = "dev-email")]
    DevFile = "dev-file",
});
choice!(LogLevel { Error = "error", Warn = "warn", Info = "info", Debug = "debug", Trace = "trace" });
choice!(LogFormat { Text = "text", Json = "json" });

/// Every setting, valid on its own. Whether the providers fit together is decided by the
/// data-mode policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub mode: Setting<MarketDataMode>,
    pub instruments: Setting<InstrumentChoice>,
    pub historical: Setting<HistoricalChoice>,
    pub live: Setting<LiveChoice>,
    pub execution: Setting<ExecutionChoice>,
    pub account: Setting<AccountChoice>,
    pub database: DatabaseSettings,
    pub http_bind_addr: Setting<SocketAddr>,
    pub log_level: Setting<LogLevel>,
    pub log_format: Setting<LogFormat>,
    pub email: Setting<EmailChoice>,
    pub keys: KeySettings,
}

/// The first and the last are required, also without a sender of emails (M6-13). Each that is
/// set must be usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySettings {
    pub signing: Secret,
    /// Public, but hidden too: somebody might enter the wrong half of a key.
    pub extra_public: Option<Secret>,
    pub codes: Secret,
}

impl Config {
    /// `read` returns the value of an environment variable, or `None` if it is not set.
    pub fn load(read: impl Fn(&str) -> Option<OsString>) -> Result<Self, Vec<SettingError>> {
        let mut reader = Reader::new(read);
        let mode = reader.choice(MARKET_DATA_MODE, MarketDataMode::Simulated);
        let instruments = reader.choice(INSTRUMENT_PROVIDER, InstrumentChoice::Local);
        let historical = reader.choice(HISTORICAL_DATA_PROVIDER, HistoricalChoice::Synthetic);
        let live = reader.choice(LIVE_MARKET_DATA_PROVIDER, LiveChoice::Simulated);
        let execution = reader.choice(EXECUTION_PROVIDER, ExecutionChoice::Paper);
        let account = reader.choice(ACCOUNT_PROVIDER, AccountChoice::Virtual);
        let database = reader.database(DATABASE_PASSWORD);
        let http_bind_addr = reader.address(HTTP_BIND_ADDR, ([127, 0, 0, 1], 8080).into());
        let log_level = reader.choice(LOG_LEVEL, LogLevel::Info);
        let log_format = reader.choice(LOG_FORMAT, LogFormat::Text);
        let email = reader.choice(EMAIL_SENDER, EmailChoice::Off);
        let secret = |text: &str| Some(Secret::new(text));
        let signing = reader.required(ACCESS_TOKEN_SIGNING_KEY, KEY_FORM, secret);
        let extra_public = reader.optional_secret(ACCESS_TOKEN_EXTRA_PUBLIC_KEYS, EXTRA_KEYS_FORM);
        let codes = reader.required(EMAIL_CODE_HMAC_KEY, KEY_FORM, secret);

        // An error leaves its setting empty, so no replacement value can slip through.
        let config = || {
            Some(Self {
                mode: mode?,
                instruments: instruments?,
                historical: historical?,
                live: live?,
                execution: execution?,
                account: account?,
                database: database?,
                http_bind_addr: http_bind_addr?,
                log_level: log_level?,
                log_format: log_format?,
                email: email?,
                keys: KeySettings {
                    signing: signing?,
                    extra_public: extra_public?,
                    codes: codes?,
                },
            })
        };
        config().ok_or_else(|| reader.into_errors())
    }
}

impl<R: Fn(&str) -> Option<OsString>> Reader<R> {
    fn choice<T: Choice>(&mut self, setting: &'static str, default: T) -> Option<Setting<T>> {
        let names: Vec<_> = T::ALL.iter().map(|choice| choice.name()).collect();
        self.setting(setting, default, &names.join(", "), |text| {
            T::ALL.iter().copied().find(|choice| choice.name() == text)
        })
    }

    /// A secret that need not be set. Its content is checked by the adapter that uses it.
    fn optional_secret(&mut self, setting: &'static str, accepted: &str) -> Option<Option<Secret>> {
        let secret = |text: &str| Some(Some(Secret::new(text)));
        Some(self.setting(setting, None, accepted, secret)?.value)
    }

    fn address(
        &mut self,
        setting: &'static str,
        default: SocketAddr,
    ) -> Option<Setting<SocketAddr>> {
        let accepted = "an IP address with a port, such as 127.0.0.1:8080";
        self.setting(setting, default, accepted, |text| text.parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Problem;

    /// The settings with a fixed form. Those of the database are tested in `settings`.
    const SETTINGS: [&str; 10] = [
        MARKET_DATA_MODE,
        INSTRUMENT_PROVIDER,
        HISTORICAL_DATA_PROVIDER,
        LIVE_MARKET_DATA_PROVIDER,
        EXECUTION_PROVIDER,
        ACCOUNT_PROVIDER,
        HTTP_BIND_ADDR,
        LOG_LEVEL,
        LOG_FORMAT,
        EMAIL_SENDER,
    ];
    const KEYS: [&str; 3] = [
        ACCESS_TOKEN_SIGNING_KEY,
        ACCESS_TOKEN_EXTRA_PUBLIC_KEYS,
        EMAIL_CODE_HMAC_KEY,
    ];

    fn load(set: &[(&str, &str)]) -> Result<Config, Vec<SettingError>> {
        let required = [
            (DATABASE_PASSWORD, "password"),
            (ACCESS_TOKEN_SIGNING_KEY, "key"),
            (EMAIL_CODE_HMAC_KEY, "another key"),
        ];
        Config::load(|name| {
            let mut set = set.iter().chain(&required);
            let found = set.find(|(key, _)| *key == name);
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
        let config = load(&[]).unwrap();
        let expected = Config {
            mode: default(MarketDataMode::Simulated),
            instruments: default(InstrumentChoice::Local),
            historical: default(HistoricalChoice::Synthetic),
            live: default(LiveChoice::Simulated),
            execution: default(ExecutionChoice::Paper),
            account: default(AccountChoice::Virtual),
            database: config.database.clone(),
            http_bind_addr: default("127.0.0.1:8080".parse().unwrap()),
            log_level: default(LogLevel::Info),
            log_format: default(LogFormat::Text),
            email: default(EmailChoice::Off),
            keys: KeySettings {
                signing: Secret::new("key"),
                extra_public: None,
                codes: Secret::new("another key"),
            },
        };
        assert_eq!(config, expected);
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
        #[cfg(not(feature = "dev-email"))]
        assert_eq!(names::<EmailChoice>(), ["none"]);
        #[cfg(feature = "dev-email")]
        assert_eq!(names::<EmailChoice>(), ["none", "dev-file"]);
    }

    #[test]
    fn two_keys_are_required_and_the_message_says_how_to_make_them() {
        let password = |name: &str| (name == DATABASE_PASSWORD).then(|| "password".into());
        let errors = Config::load(password).unwrap_err();
        let messages: Vec<_> = errors.iter().map(ToString::to_string).collect();
        let expected = [ACCESS_TOKEN_SIGNING_KEY, EMAIL_CODE_HMAC_KEY].map(|key| {
            format!(
                "{key}: not set. Accepted: 32 random bytes in base64url, as `npm run auth:keys` \
                 makes them"
            )
        });
        assert_eq!(messages, expected);
    }

    #[test]
    fn a_key_is_never_empty_and_never_shown() {
        for setting in KEYS {
            assert_eq!(problem(setting, ""), Problem::Empty);
            let config = load(&[(setting, "private")]).unwrap();
            let keys = &config.keys;
            let set = [
                Some(&keys.signing),
                keys.extra_public.as_ref(),
                Some(&keys.codes),
            ];
            let set = set.into_iter().flatten().map(Secret::reveal);
            assert_eq!(set.filter(|key| *key == "private").count(), 1);
            assert!(!format!("{config:?}").contains("private"));
        }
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
        for setting in SETTINGS.into_iter().chain(KEYS) {
            let read = |name: &str| match name {
                _ if name == setting => Some(raw.clone()),
                DATABASE_PASSWORD | ACCESS_TOKEN_SIGNING_KEY | EMAIL_CODE_HMAC_KEY => {
                    Some("secret".into())
                }
                _ => None,
            };
            let errors = Config::load(read).unwrap_err();
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].problem, Problem::NotUnicode);
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let errors = Config::load(|_| Some("nonsense".into())).unwrap_err();
        let settings: Vec<_> = errors.iter().map(|error| error.setting).collect();
        let mut expected = SETTINGS.to_vec();
        expected.splice(6..6, ["DATABASE_PORT", "PGOPTIONS"]);
        assert_eq!(settings, expected);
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

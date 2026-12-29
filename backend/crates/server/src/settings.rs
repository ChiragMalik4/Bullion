//! Reads settings from environment variables, for the server and the migration command.
//!
//! Only a variable that is not set gets its default. Anything else must be an accepted
//! value, exactly as written: nothing is trimmed, corrected or replaced. All problems are
//! reported together, and never with the value, which may be a misplaced secret.

use std::ffi::OsString;
use std::fmt;

pub const DATABASE_PORT: &str = "DATABASE_PORT";
pub const DATABASE_NAME: &str = "DATABASE_NAME";
/// SQLx would add its content to every connection.
const PGOPTIONS: &str = "PGOPTIONS";

/// A valid value, and whether it was set or is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting<T> {
    pub value: T,
    pub is_default: bool,
}

/// A value that no output may contain.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    /// Only for the place that needs it.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "(hidden)")
    }
}

/// How to reach the database. The address is always 127.0.0.1, and the role belongs to the
/// program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseSettings {
    pub port: Setting<u16>,
    pub name: Setting<String>,
    pub password: Secret,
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
    Missing,
    Empty,
    NotUnicode,
    Unknown,
    NotSupported,
    /// In the right form, but it must not be used. Says why, without the value.
    #[allow(dead_code, reason = "the migration command has no such setting")]
    Refused(&'static str),
}

impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let problem = match self.problem {
            Problem::Missing => "not set",
            Problem::Empty => "set, but empty",
            Problem::NotUnicode => "not valid text",
            Problem::Unknown => "unknown value",
            Problem::NotSupported => "not supported",
            Problem::Refused(why) => why,
        };
        let Self {
            setting, accepted, ..
        } = self;
        write!(f, "{setting}: {problem}. Accepted: {accepted}")
    }
}

/// Collects every problem instead of stopping at the first.
pub struct Reader<R> {
    read: R,
    errors: Vec<SettingError>,
}

impl<R: Fn(&str) -> Option<OsString>> Reader<R> {
    /// `read` returns the value of an environment variable, or `None` if it is not set.
    pub const fn new(read: R) -> Self {
        Self {
            read,
            errors: Vec::new(),
        }
    }

    pub fn into_errors(self) -> Vec<SettingError> {
        self.errors
    }

    /// `password` is the name of the setting with the password of the program's role.
    pub fn database(&mut self, password: &'static str) -> Option<DatabaseSettings> {
        let port = self.setting(DATABASE_PORT, 5432, "a port from 1 to 65535", |text| {
            let is_number = text.bytes().all(|byte| byte.is_ascii_digit());
            let port = text.parse().ok().filter(|port| *port > 0);
            port.filter(|_| is_number)
        });
        let accepted = "letters, digits, _ and -, at most 63";
        let name = self.setting(DATABASE_NAME, "bullion".to_owned(), accepted, |text| {
            let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
            (text.len() <= 63 && text.bytes().all(is_allowed)).then(|| text.to_owned())
        });
        let secret = self.required(password, "the password of the database role", |text| {
            Some(Secret::new(text))
        });
        if (self.read)(PGOPTIONS).is_some() {
            self.report(
                PGOPTIONS,
                Problem::NotSupported,
                "nothing, it must not be set",
            );
            return None;
        }
        Some(DatabaseSettings {
            port: port?,
            name: name?,
            password: secret?,
        })
    }

    pub fn setting<T>(
        &mut self,
        setting: &'static str,
        default: T,
        accepted: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<Setting<T>> {
        if (self.read)(setting).is_none() {
            return Some(Setting {
                value: default,
                is_default: true,
            });
        }
        let value = self.required(setting, accepted, parse)?;
        Some(Setting {
            value,
            is_default: false,
        })
    }

    pub fn required<T>(
        &mut self,
        setting: &'static str,
        accepted: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let raw = (self.read)(setting);
        let parsed = match raw.as_ref().map(|raw| raw.to_str()) {
            None => Err(Problem::Missing),
            Some(None) => Err(Problem::NotUnicode),
            Some(Some("")) => Err(Problem::Empty),
            Some(Some(text)) => parse(text).ok_or(Problem::Unknown),
        };
        parsed
            .map_err(|problem| self.report(setting, problem, accepted))
            .ok()
    }

    fn report(&mut self, setting: &'static str, problem: Problem, accepted: &str) {
        self.errors.push(SettingError {
            setting,
            problem,
            accepted: accepted.to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "DATABASE_PASSWORD";

    fn load(set: &[(&str, &str)]) -> Result<DatabaseSettings, Vec<SettingError>> {
        let mut reader = Reader::new(|name: &str| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.into())
        });
        let settings = reader.database(PASSWORD);
        settings.ok_or_else(|| reader.into_errors())
    }

    fn problems(set: &[(&str, &str)]) -> Vec<(&'static str, Problem)> {
        let errors = load(set).unwrap_err();
        errors.iter().map(|e| (e.setting, e.problem)).collect()
    }

    #[test]
    fn only_the_password_is_required() {
        let settings = load(&[(PASSWORD, "p")]).unwrap();
        assert_eq!(
            (settings.port.value, settings.port.is_default),
            (5432, true)
        );
        assert_eq!(settings.name.value, "bullion");
        assert_eq!(settings.password.reveal(), "p");
        assert_eq!(problems(&[]), [(PASSWORD, Problem::Missing)]);
        assert_eq!(problems(&[(PASSWORD, "")]), [(PASSWORD, Problem::Empty)]);
    }

    #[test]
    fn a_password_is_used_exactly_as_written_and_never_shown() {
        let password = " pass:word@/%41 ";
        let settings = load(&[(PASSWORD, password)]).unwrap();
        assert_eq!(settings.password.reveal(), password);
        let shown = format!("{settings:?} {:#?}", settings.password);
        assert!(
            shown.contains("(hidden)") && !shown.contains("word@"),
            "{shown}"
        );
    }

    #[test]
    fn port_and_name_are_not_corrected() {
        let with = |setting, value| [(PASSWORD, "p"), (setting, value)];
        for port in ["1", "5432", "65535"] {
            assert!(load(&with(DATABASE_PORT, port)).is_ok(), "{port}");
        }
        for wrong in ["0", "65536", "+5432", "-1", " 5432", "5432 ", "x", "5432/x"] {
            let found = problems(&with(DATABASE_PORT, wrong));
            assert_eq!(found, [(DATABASE_PORT, Problem::Unknown)], "{wrong}");
        }
        let longest = "a".repeat(63);
        for name in ["bullion", "_test-1", &longest] {
            assert!(load(&with(DATABASE_NAME, name)).is_ok(), "{name}");
        }
        for wrong in ["a b", "a/b", "a?host=x", "é", &(longest.clone() + "a")] {
            let found = problems(&with(DATABASE_NAME, wrong));
            assert_eq!(found, [(DATABASE_NAME, Problem::Unknown)], "{wrong}");
        }
    }

    #[test]
    fn every_problem_is_reported_at_once_and_without_the_value() {
        let set = [
            (DATABASE_PORT, "misplaced secret"),
            (DATABASE_NAME, "misplaced secret"),
            ("PGOPTIONS", "misplaced secret"),
        ];
        let expected = [
            (DATABASE_PORT, Problem::Unknown),
            (DATABASE_NAME, Problem::Unknown),
            (PASSWORD, Problem::Missing),
            ("PGOPTIONS", Problem::NotSupported),
        ];
        assert_eq!(problems(&set), expected);
        for error in load(&set).unwrap_err() {
            assert!(!error.to_string().contains("misplaced"), "{error}");
        }
        assert_eq!(
            load(&[]).unwrap_err()[0].to_string(),
            "DATABASE_PASSWORD: not set. Accepted: the password of the database role"
        );
    }
}

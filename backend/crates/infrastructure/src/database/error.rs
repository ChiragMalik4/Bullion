use std::io;

use thiserror::Error;

use super::SchemaProblem;

/// Why the database could not be used. Holds neither a password nor the text of PostgreSQL,
/// which may contain names and values.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DatabaseError {
    #[error("it cannot be reached: {0}")]
    Unreachable(io::ErrorKind),
    #[error("it did not answer in time")]
    TimedOut,
    #[error("it refused the role or its password")]
    LoginRefused,
    #[error("there is no database with this name")]
    UnknownDatabase,
    /// The error code of PostgreSQL.
    #[error("it reported the error {0}")]
    Reported(String),
    #[error("its answer was not understood")]
    Unexpected,
    #[error(transparent)]
    Schema(SchemaProblem),
}

impl From<sqlx::Error> for DatabaseError {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::Io(error) => Self::Unreachable(error.kind()),
            sqlx::Error::PoolTimedOut => Self::TimedOut,
            sqlx::Error::Database(error) => match error.code().as_deref() {
                Some("28P01" | "28000") => Self::LoginRefused,
                Some("3D000") => Self::UnknownDatabase,
                Some(code) => Self::Reported(code.to_owned()),
                None => Self::Unexpected,
            },
            _ => Self::Unexpected,
        }
    }
}

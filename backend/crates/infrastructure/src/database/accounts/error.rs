use application::ports::RepositoryError;
use domain::DomainError;
use tracing::{error, warn};

use super::super::DatabaseError;

pub(super) const LOCK_TIMEOUT: &str = "55P03";

/// Why one operation failed, before it is known which one it was.
#[derive(Debug)]
pub(super) enum Failure {
    /// The caller learns this reason.
    Refused(RepositoryError),
    Database(sqlx::Error),
}

impl From<RepositoryError> for Failure {
    fn from(error: RepositoryError) -> Self {
        Self::Refused(error)
    }
}

impl From<DomainError> for Failure {
    fn from(error: DomainError) -> Self {
        Self::Refused(RepositoryError::InvalidRecord(error))
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// What must have changed exactly one row. The lock makes sure of it, and this notices if not.
pub(super) fn one_row(rows: u64) -> Result<(), Failure> {
    if rows == 1 {
        Ok(())
    } else {
        Err(RepositoryError::NotWritable.into())
    }
}

pub(super) fn code(error: &sqlx::Error) -> Option<String> {
    let error = error.as_database_error()?;
    Some(error.code()?.into_owned())
}

impl Failure {
    /// Translates what PostgreSQL reported and logs what the caller cannot act on.
    pub fn explain(self, operation: &'static str) -> RepositoryError {
        let error = match self {
            Self::Refused(reason) => return reason,
            Self::Database(error) => error,
        };
        match code(&error).as_deref() {
            Some("23505") => RepositoryError::Duplicate,
            Some("23503") => RepositoryError::MissingReference,
            // A sum that does not fit.
            Some("22003") => RepositoryError::InvalidRecord(DomainError::Overflow),
            _ => {
                log(operation, error);
                RepositoryError::Unavailable
            }
        }
    }
}

/// Never the text of PostgreSQL: it contains the values of a refused record.
pub(super) fn log(operation: &'static str, error: sqlx::Error) {
    let constraint = error.as_database_error().and_then(|e| e.constraint());
    let constraint = constraint.unwrap_or("-").to_owned();
    // Connections, resources, limits, deadlocks and a database that is stopped.
    let passes = match code(&error) {
        Some(code) => ["08", "40", "53", "55", "57"].contains(&code.get(..2).unwrap_or("")),
        None => matches!(error, sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut),
    };
    let reason = DatabaseError::from(error);
    if passes {
        warn!(operation, %reason, "PostgreSQL could not be used");
    } else {
        // A defect: a missing right, a broken rule or a record that cannot be read.
        error!(operation, %reason, constraint, "PostgreSQL refused a statement");
    }
}

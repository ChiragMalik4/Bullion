use domain::{DomainError, ProviderCode};
use thiserror::Error;

/// Why a provider call failed. Vendor messages are logged by the adapter and never
/// passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderErrorKind {
    Timeout,
    RateLimited,
    Unavailable,
    NotFound,
    Unauthorized,
    /// The provider answered with something that cannot be used.
    InvalidResponse,
    /// The provider does not offer this. A stub returns it for every data operation.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("provider {}: {kind:?}", .provider.as_str())]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    pub provider: ProviderCode,
    /// Whether repeating the same **read** may help. Never a reason to repeat an
    /// execution.
    pub retryable: bool,
}

/// Why an order was not reported as executed. The two cases need opposite handling.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ExecutionError {
    /// The order was **definitely** not executed. The caller may reject it.
    #[error("the order was not executed: {0}")]
    NotExecuted(ProviderError),
    /// The order may have been executed, for example after a timeout. The caller must
    /// roll back and must never record a rejection.
    #[error("it is not known whether the order was executed: {0}")]
    OutcomeUnknown(ProviderError),
}

/// A repository operation failed. The transaction can no longer be committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RepositoryError {
    #[error("the record already exists")]
    Duplicate,
    #[error("the record does not exist")]
    NotFound,
    /// The new record refers to something that is not stored, such as an unknown
    /// portfolio, listing or trade.
    #[error("the record refers to another one that does not exist")]
    MissingReference,
    /// The record is final: an archived portfolio and everything in it, a finished order,
    /// or a closing price that is already set.
    #[error("the record can no longer change")]
    NotWritable,
    /// Someone else changed the record since it was read.
    #[error("the record has a different version than expected")]
    VersionConflict,
    /// The record to write belongs to another account than the transaction does.
    #[error("the record belongs to another account")]
    WrongAccount,
    /// The storage has no place for this kind of record yet. Trying again does not help.
    #[error("the storage does not support this")]
    Unsupported,
    #[error("a stored record is not valid: {0}")]
    InvalidRecord(DomainError),
    #[error("the storage is unavailable")]
    Unavailable,
}

/// A transaction could not be started or rolled back cleanly. Nothing was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UnitOfWorkError {
    #[error("the storage is unavailable")]
    Unavailable,
}

/// A commit did not succeed. The two cases need different handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CommitError {
    /// Nothing was stored.
    #[error("the transaction was rolled back")]
    RolledBack,
    /// The connection failed during the commit, so everything or nothing was stored.
    /// Never retry automatically: the client repeats the request with the same
    /// idempotency key.
    #[error("it is not known whether the transaction was committed")]
    OutcomeUnknown,
}

/// A change of a session was not confirmed. The two cases need different handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SessionStoreError {
    /// Nothing was stored.
    #[error(transparent)]
    Repository(#[from] RepositoryError),
    /// Everything or nothing was stored. Never repeat it automatically.
    #[error("it is not known whether the change was stored")]
    OutcomeUnknown,
}

impl From<CommitError> for SessionStoreError {
    fn from(error: CommitError) -> Self {
        match error {
            CommitError::RolledBack => Self::Repository(RepositoryError::Unavailable),
            CommitError::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AccountError {
    /// The account stayed locked by another transaction for too long. Already rolled
    /// back; the same request may be repeated.
    #[error("the account is busy")]
    AccountBusy,
    #[error("the account or portfolio does not exist")]
    NotFound,
    /// The portfolio named in the request is no longer the active one.
    #[error("the portfolio is not active")]
    PortfolioNotActive,
    /// The provider does not offer this. A stub returns it for every operation.
    #[error("the account provider does not support this")]
    Unsupported,
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error(transparent)]
    Repository(#[from] RepositoryError),
}

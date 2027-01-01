//! Accounts, portfolios and the cash ledger, and users with their sessions and codes (ADR-0008).
//!
//! Everything about one account happens in one transaction, which locks the row of the
//! account first. PostgreSQL holds the lock, so it also works between several servers.

mod cleanup;
mod codes;
mod deletion;
mod error;
mod postponed;
mod repositories;
mod session;
mod sessions;
mod transaction;
mod users;

use std::time::Duration;

use application::ports::{
    AccountError, AccountPersistence, AccountUnitOfWork, OrderUnitOfWork, RegistrationUnitOfWork,
    RegistrationUnitOfWorkFactory, RepositoryError, UnitOfWorkError,
};
use async_trait::async_trait;
use domain::{AccountId, Balances, Holding, PortfolioId};
use sqlx::PgPool;

pub use self::cleanup::PostgresCleanUp;
pub use self::codes::PostgresCodes;
pub use self::deletion::PostgresDeletion;
use self::error::Failure;
use self::repositories::read_balances;
use self::session::Session;
pub use self::sessions::PostgresSessions;
use self::transaction::{AccountTransaction, RegistrationTransaction};
pub use self::users::{PostgresCredentials, PostgresOwnCredentials, PostgresUsers};
use super::Database;
use super::reading::Reads;

/// How long the adapter waits before it gives up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountLimits {
    /// For an account that another transaction has locked.
    pub lock: Duration,
    /// For any answer of PostgreSQL. Longer than its own limit for a statement, so it only
    /// matters if nothing arrives at all.
    pub answer: Duration,
}

impl Default for AccountLimits {
    fn default() -> Self {
        Self {
            lock: Duration::from_secs(3),
            answer: Duration::from_secs(12),
        }
    }
}

/// Stores accounts in PostgreSQL. Only the account provider and the registration use case
/// may receive it, each as the port it needs.
#[derive(Clone)]
pub struct PostgresAccounts {
    transactions: PgPool,
    reads: Reads,
    limits: AccountLimits,
}

impl Database {
    pub fn accounts(&self, limits: AccountLimits) -> PostgresAccounts {
        PostgresAccounts {
            transactions: self.transactions.clone(),
            reads: self.reads.clone(),
            limits,
        }
    }
}

impl PostgresAccounts {
    async fn begin(&self, id: AccountId) -> Result<AccountTransaction, AccountError> {
        let session = Session::begin(&self.transactions, self.limits).await?;
        AccountTransaction::lock(session, id).await
    }
}

#[async_trait]
impl AccountPersistence for PostgresAccounts {
    async fn begin_for_order(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError> {
        Ok(Box::new(self.begin(account_id).await?))
    }

    async fn begin_for_management(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError> {
        Ok(Box::new(self.begin(account_id).await?))
    }

    async fn read_balances(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError> {
        let read = async |c: &mut _| read_balances(c, account_id, portfolio_id).await;
        let balances = self.reads.read(self.limits.answer, read).await;
        let balances = balances.map_err(|error| Failure::from(error).explain("read balances"))?;
        balances.ok_or(AccountError::NotFound)
    }

    async fn read_holdings(
        &self,
        _: AccountId,
        _: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        Err(RepositoryError::Unsupported.into())
    }
}

#[async_trait]
impl RegistrationUnitOfWorkFactory for PostgresAccounts {
    async fn begin(&self) -> Result<Box<dyn RegistrationUnitOfWork>, UnitOfWorkError> {
        let session = Session::begin(&self.transactions, self.limits).await;
        let session = session.map_err(|_| UnitOfWorkError::Unavailable)?;
        Ok(Box::new(RegistrationTransaction::new(session)))
    }
}

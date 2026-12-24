use async_trait::async_trait;
use domain::{AccountId, Balances, Holding, PortfolioId};

use super::{AccountError, AccountUnitOfWork, OrderUnitOfWork};

/// Storage for the account provider, and for nothing else: a service that held this
/// could lock accounts without going through [`AccountProvider`](super::AccountProvider).
///
/// Both `begin` operations start a transaction and lock the account in one step. They
/// return `AccountBusy` if the lock is not free in time, and `NotFound` if there is no
/// such account. In both cases the transaction has already been rolled back.
#[async_trait]
pub trait AccountPersistence: Send + Sync {
    async fn begin_for_order(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError>;

    async fn begin_for_management(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError>;

    async fn read_balances(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError>;

    /// Every holding of the portfolio, including those sold completely.
    async fn read_holdings(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError>;
}

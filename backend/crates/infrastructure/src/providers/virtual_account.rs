use application::ports::{
    AccountError, AccountManagement, AccountProvider, AccountQueries, AccountReader, AccountStore,
    AccountUnitOfWork, FundsCheck, NewAccount, NewAccountStore, OrderAccountAccess, OrderCheck,
    OrderUnitOfWork, ResetRequest,
};
use application::{AccountCapabilities, Capability, UnavailableReason};
use async_trait::async_trait;
use domain::{AccountId, Balances, Holding, Money, Portfolio, PortfolioId};

/// `ACCOUNT_PROVIDER=virtual`. A stub until Phase 3, when it receives its storage.
#[derive(Debug, Default)]
pub struct VirtualAccountAdapter;

impl AccountProvider for VirtualAccountAdapter {
    fn capabilities(&self) -> AccountCapabilities {
        AccountCapabilities {
            features: Capability::Unavailable(UnavailableReason::NotImplemented),
        }
    }
}

#[async_trait]
impl OrderAccountAccess for VirtualAccountAdapter {
    async fn lock_for_order(&self, _: AccountId) -> Result<Box<dyn OrderUnitOfWork>, AccountError> {
        Err(AccountError::Unsupported)
    }

    async fn check_order(
        &self,
        _: &mut dyn AccountReader,
        _: OrderCheck,
    ) -> Result<FundsCheck, AccountError> {
        Err(AccountError::Unsupported)
    }
}

#[async_trait]
impl AccountManagement for VirtualAccountAdapter {
    async fn open_account(
        &self,
        _: &mut dyn NewAccountStore,
        _: NewAccount,
        _: Money,
    ) -> Result<Portfolio, AccountError> {
        Err(AccountError::Unsupported)
    }

    async fn lock_for_management(
        &self,
        _: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError> {
        Err(AccountError::Unsupported)
    }

    async fn reset_portfolio(
        &self,
        _: &mut dyn AccountStore,
        _: ResetRequest,
    ) -> Result<Portfolio, AccountError> {
        Err(AccountError::Unsupported)
    }
}

#[async_trait]
impl AccountQueries for VirtualAccountAdapter {
    async fn get_balances(&self, _: AccountId, _: PortfolioId) -> Result<Balances, AccountError> {
        Err(AccountError::Unsupported)
    }

    async fn get_holdings(
        &self,
        _: AccountId,
        _: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        Err(AccountError::Unsupported)
    }
}

use std::sync::Arc;

use application::ports::{
    AccountError, AccountManagement, AccountPersistence, AccountProvider, AccountQueries,
    AccountReader, AccountStore, AccountUnitOfWork, Clock, FundsCheck, IdGenerator, NewAccount,
    NewAccountStore, OrderAccountAccess, OrderCheck, OrderUnitOfWork, ResetRequest,
};
use application::{AccountCapabilities, AccountFeatures, AccountKind, Capability, Currency};
use async_trait::async_trait;
use domain::{
    AccountId, Balances, DomainError, Holding, LedgerEntry, LedgerEntryData, LedgerEntryId,
    LedgerEntryKind, Money, Portfolio, PortfolioData, PortfolioId, PortfolioStatus,
};

/// `ACCOUNT_PROVIDER=virtual`: accounts with virtual money, owned by Bullion.
///
/// Opens, locks and reads accounts. Checking orders, resetting a portfolio and listing
/// holdings need the records of Phase 7 and are refused until then.
pub struct VirtualAccountAdapter {
    persistence: Arc<dyn AccountPersistence>,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
}

impl VirtualAccountAdapter {
    pub fn new(
        persistence: Arc<dyn AccountPersistence>,
        ids: Arc<dyn IdGenerator>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            persistence,
            ids,
            clock,
        }
    }

    /// An unused portfolio, and the ledger entry that explains its cash.
    fn funded_portfolio(
        &self,
        account_id: AccountId,
        capital: Money,
    ) -> Result<(Portfolio, LedgerEntry), DomainError> {
        let id = PortfolioId::from_uuid(self.ids.new_id());
        let created_at = self.clock.now();
        let portfolio = Portfolio::new(PortfolioData {
            id,
            account_id,
            status: PortfolioStatus::Active,
            initial_capital: capital,
            balances: Balances {
                cash: capital,
                realized_pnl_gross: Money::ZERO,
                realized_pnl_net: Money::ZERO,
                charges_total: Money::ZERO,
            },
            version: 1,
            created_at,
        })?;
        let credit = LedgerEntry::new(LedgerEntryData {
            id: LedgerEntryId::from_uuid(self.ids.new_id()),
            portfolio_id: id,
            kind: LedgerEntryKind::InitialCredit,
            amount: capital,
            balance_after: capital,
            created_at,
        })?;
        Ok((portfolio, credit))
    }
}

impl AccountProvider for VirtualAccountAdapter {
    fn capabilities(&self) -> AccountCapabilities {
        AccountCapabilities {
            features: Capability::Available(AccountFeatures {
                account_kind: AccountKind::Paper,
                currency: Currency::Inr,
                max_active_portfolios: 1,
                portfolio_reset: false,
            }),
        }
    }
}

#[async_trait]
impl OrderAccountAccess for VirtualAccountAdapter {
    async fn lock_for_order(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError> {
        self.persistence.begin_for_order(account_id).await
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
    /// Validates everything before the first record is stored.
    async fn open_account(
        &self,
        store: &mut dyn NewAccountStore,
        account: NewAccount,
        capital: Money,
    ) -> Result<Portfolio, AccountError> {
        let (portfolio, credit) = self.funded_portfolio(account.id, capital)?;
        let store = store.insert_account(account).await?;
        store.portfolios().insert(&portfolio).await?;
        store.ledger().append(&[credit]).await?;
        Ok(portfolio)
    }

    async fn lock_for_management(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError> {
        self.persistence.begin_for_management(account_id).await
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
    async fn get_balances(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError> {
        let persistence = &self.persistence;
        persistence.read_balances(account_id, portfolio_id).await
    }

    async fn get_holdings(
        &self,
        _: AccountId,
        _: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        Err(AccountError::Unsupported)
    }
}

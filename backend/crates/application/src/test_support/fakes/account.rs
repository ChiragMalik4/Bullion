use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    AccountId, Balances, DomainError, Holding, LedgerEntry, LedgerEntryData, LedgerEntryId,
    LedgerEntryKind, Money, Portfolio, PortfolioData, PortfolioId, PortfolioStatus, Side,
};

use super::mode::{Mode, Switch};
use crate::ports::{
    AccountError, AccountManagement, AccountPersistence, AccountProvider, AccountQueries,
    AccountReader, AccountStore, AccountUnitOfWork, Clock, FundsCheck, IdGenerator, NewAccount,
    NewAccountStore, OrderAccountAccess, OrderCheck, OrderUnitOfWork, ProviderErrorKind,
    RepositoryError, ResetRequest,
};
use crate::{AccountCapabilities, AccountFeatures, AccountKind, Currency};

/// An account provider with only the rules that its contract needs. Works on any
/// persistence and never sees which one it is.
pub struct FakeAccountProvider {
    switch: Switch,
    persistence: Arc<dyn AccountPersistence>,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
}

impl FakeAccountProvider {
    pub fn new(
        persistence: Arc<dyn AccountPersistence>,
        ids: Arc<dyn IdGenerator>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            switch: Switch::working("fake-account"),
            persistence,
            ids,
            clock,
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.switch.set(mode);
    }

    fn check(&self) -> Result<(), AccountError> {
        self.switch.check().map_err(|error| match error.kind {
            ProviderErrorKind::Unsupported => AccountError::Unsupported,
            _ => RepositoryError::Unavailable.into(),
        })
    }

    async fn start_portfolio(
        &self,
        store: &mut dyn AccountStore,
        portfolio: Portfolio,
    ) -> Result<Portfolio, AccountError> {
        let data = portfolio.data();
        let credit = LedgerEntry::new(LedgerEntryData {
            id: LedgerEntryId::from_uuid(self.ids.new_id()),
            portfolio_id: data.id,
            kind: LedgerEntryKind::InitialCredit,
            amount: data.initial_capital,
            balance_after: data.initial_capital,
            created_at: data.created_at,
        })?;
        store.portfolios().insert(&portfolio).await?;
        store.ledger().append(&[credit]).await?;
        Ok(portfolio)
    }

    fn new_portfolio(
        &self,
        account_id: AccountId,
        capital: Money,
    ) -> Result<Portfolio, DomainError> {
        Portfolio::new(PortfolioData {
            id: PortfolioId::from_uuid(self.ids.new_id()),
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
            created_at: self.clock.now(),
        })
    }
}

impl AccountProvider for FakeAccountProvider {
    fn capabilities(&self) -> AccountCapabilities {
        let features = self.switch.capability(|| AccountFeatures {
            account_kind: AccountKind::Paper,
            currency: Currency::Inr,
            max_active_portfolios: 1,
            portfolio_reset: true,
        });
        AccountCapabilities { features }
    }
}

#[async_trait]
impl OrderAccountAccess for FakeAccountProvider {
    async fn lock_for_order(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError> {
        self.check()?;
        self.persistence.begin_for_order(account_id).await
    }

    async fn check_order(
        &self,
        account: &mut dyn AccountReader,
        check: OrderCheck,
    ) -> Result<FundsCheck, AccountError> {
        self.check()?;
        let portfolio = account.find_portfolio(check.portfolio_id).await?;
        let portfolio = portfolio.ok_or(AccountError::NotFound)?;
        if !portfolio.is_active() {
            return Err(AccountError::PortfolioNotActive);
        }
        if check.side == Side::Sell {
            let holding = account
                .find_holding(check.portfolio_id, check.security_id)
                .await?;
            if holding.is_none_or(|h| h.data().quantity < check.quantity) {
                return Ok(FundsCheck::InsufficientHoldings);
            }
        }
        let cash = portfolio.data().balances.cash;
        if cash.checked_add(check.cash_change)?.is_negative() {
            return Ok(FundsCheck::InsufficientFunds);
        }
        Ok(FundsCheck::Sufficient)
    }
}

#[async_trait]
impl AccountManagement for FakeAccountProvider {
    async fn open_account(
        &self,
        store: &mut dyn NewAccountStore,
        account: NewAccount,
        capital: Money,
    ) -> Result<Portfolio, AccountError> {
        self.check()?;
        let portfolio = self.new_portfolio(account.id, capital)?;
        let store = store.insert_account(account).await?;
        self.start_portfolio(store, portfolio).await
    }

    async fn lock_for_management(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError> {
        self.check()?;
        self.persistence.begin_for_management(account_id).await
    }

    async fn reset_portfolio(
        &self,
        store: &mut dyn AccountStore,
        request: ResetRequest,
    ) -> Result<Portfolio, AccountError> {
        self.check()?;
        let active = store.active_portfolio().await?;
        let active = active.filter(|p| p.data().id == request.expected_portfolio_id);
        let old = *active.ok_or(AccountError::PortfolioNotActive)?.data();
        let new = self.new_portfolio(old.account_id, request.capital)?;

        // Without its closing price a holding of the archived portfolio has no value.
        let open = store.open_holdings(old.id).await?;
        let priced = |h: &Holding| {
            let mut quotes = request.closing_quotes.iter();
            quotes.any(|q| q.security_id == h.data().security_id)
        };
        if !open.iter().all(priced) {
            return Err(DomainError::InconsistentHolding.into());
        }
        store
            .holdings()
            .record_closing_quotes(old.id, &request.closing_quotes)
            .await?;
        let archived = Portfolio::new(PortfolioData {
            status: PortfolioStatus::Archived {
                at: self.clock.now(),
            },
            version: old.version + 1,
            ..old
        })?;
        store.portfolios().save(&archived, old.version).await?;
        self.start_portfolio(store, new).await
    }
}

#[async_trait]
impl AccountQueries for FakeAccountProvider {
    async fn get_balances(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError> {
        self.check()?;
        self.persistence
            .read_balances(account_id, portfolio_id)
            .await
    }

    async fn get_holdings(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        self.check()?;
        self.persistence
            .read_holdings(account_id, portfolio_id)
            .await
    }
}

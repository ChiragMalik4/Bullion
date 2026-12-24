use async_trait::async_trait;
use domain::{
    AccountId, Balances, Holding, Money, Portfolio, PortfolioId, Quantity, SecurityId, Side,
};

use super::{
    AccountError, AccountReader, AccountStore, AccountUnitOfWork, NewAccount, NewAccountStore,
    OrderUnitOfWork, SecurityClosingQuote,
};
use crate::AccountCapabilities;

/// Owns the virtual account: its lock, its portfolios and its rules.
///
/// One port in three parts, so that each service receives only the part it needs. A part
/// cannot be converted into another part or into the whole. The provider writes no
/// trades and never commits.
pub trait AccountProvider: OrderAccountAccess + AccountManagement + AccountQueries {
    fn capabilities(&self) -> AccountCapabilities;
}

/// What `OrderService` may ask of the account provider.
#[async_trait]
pub trait OrderAccountAccess: Send + Sync {
    /// Starts a transaction with the account locked. The caller owns it and must commit
    /// it or roll it back.
    async fn lock_for_order(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError>;

    /// Whether the cash or shares suffice. A portfolio that the account does not have is
    /// `NotFound`, and an archived one `PortfolioNotActive`. Reserves nothing: the lock
    /// held by the transaction of `account` keeps the answer true until that transaction
    /// ends.
    async fn check_order(
        &self,
        account: &mut dyn AccountReader,
        check: OrderCheck,
    ) -> Result<FundsCheck, AccountError>;
}

/// What registration and portfolio reset may ask of the account provider. Never given
/// to `OrderService`.
#[async_trait]
pub trait AccountManagement: Send + Sync {
    /// Stores the account, its first portfolio and the credit of `capital`. The caller
    /// commits, or rolls back if this fails.
    async fn open_account(
        &self,
        store: &mut dyn NewAccountStore,
        account: NewAccount,
        capital: Money,
    ) -> Result<Portfolio, AccountError>;

    /// Starts a transaction with the account locked. The caller owns it and must commit
    /// it or roll it back.
    async fn lock_for_management(
        &self,
        account_id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError>;

    /// Archives the active portfolio and opens a new one. The caller commits, or rolls
    /// back if this fails.
    async fn reset_portfolio(
        &self,
        store: &mut dyn AccountStore,
        request: ResetRequest,
    ) -> Result<Portfolio, AccountError>;
}

/// Plain reads without a lock. The answer may be outdated at once, so it must never
/// decide whether an order goes through.
///
/// Both IDs are needed: a portfolio of another account is `NotFound`.
#[async_trait]
pub trait AccountQueries: Send + Sync {
    async fn get_balances(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError>;

    /// Every holding of the portfolio, including those sold completely.
    async fn get_holdings(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderCheck {
    pub portfolio_id: PortfolioId,
    pub security_id: SecurityId,
    pub side: Side,
    pub quantity: Quantity,
    /// How the order would change the cash, charges included. Negative for a purchase,
    /// and for a sale whose charges exceed its value.
    pub cash_change: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FundsCheck {
    Sufficient,
    InsufficientFunds,
    InsufficientHoldings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetRequest {
    /// The portfolio the user wants to end. If it is no longer active, nothing happens,
    /// so a repeated request is harmless.
    pub expected_portfolio_id: PortfolioId,
    pub capital: Money,
    /// One for each holding that is still open.
    pub closing_quotes: Vec<SecurityClosingQuote>,
}

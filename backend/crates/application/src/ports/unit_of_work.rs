//! Transactions, one type for each kind of use case (ADR-0008).
//!
//! Every adapter must keep these promises, which the compiler cannot check:
//!
//! - Dropping an unfinished transaction rolls it back and releases its lock.
//! - After any repository operation has failed, `commit` stores nothing and returns
//!   [`CommitError::RolledBack`], even if the caller ignored the failure.
//! - The lock is held until the transaction ends. There is no way to release it early.
//! - Nothing else keeps a way to use or end a transaction that was handed to a caller.
//!
//! `commit` and `rollback` take the transaction by value and everything it lends out is
//! borrowed from it, so nothing remains usable afterwards.

use async_trait::async_trait;
use domain::{AccountId, UserId};
use time::OffsetDateTime;

use super::{
    AccountReader, CommitError, HoldingRepository, LedgerRepository, NewUserStore, OrderRepository,
    PortfolioRepository, RepositoryError, TradeReader, TradeRepository, UnitOfWorkError,
};
use crate::SettlementAccess;

/// The transaction of one order, with its account locked. Owned by `OrderService`,
/// which alone decides how it ends.
///
/// It must not extend [`AccountStore`] or [`SettlementStore`]: that would let
/// `OrderService` write trades, the ledger, holdings and portfolios.
#[async_trait]
pub trait OrderUnitOfWork: Send {
    fn account_id(&self) -> AccountId;

    fn orders(&mut self) -> &mut dyn OrderRepository;

    fn trade_history(&mut self) -> &mut dyn TradeReader;

    fn account(&mut self) -> &mut dyn AccountReader;

    /// Permission to settle, to be passed on to `SettlementService`. If settlement
    /// fails, the caller must roll back.
    fn settlement(&mut self) -> SettlementAccess<'_>;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

/// The transaction of an account-management use case, such as a portfolio reset, with
/// the account locked.
#[async_trait]
pub trait AccountUnitOfWork: Send {
    fn account_id(&self) -> AccountId;

    fn store(&mut self) -> &mut dyn AccountStore;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

/// The transaction of a registration: the user with their watchlist, first session, first code and
/// audit entry, the account, its first portfolio and the initial credit are stored together or
/// not at all.
///
/// Can only add records. It gives no access to existing users or accounts. If it has stored
/// a user, an account of anybody else is refused with
/// [`WrongAccount`](RepositoryError::WrongAccount).
#[async_trait]
pub trait RegistrationUnitOfWork: Send {
    fn new_user(&mut self) -> &mut dyn NewUserStore;

    fn new_account(&mut self) -> &mut dyn NewAccountStore;

    async fn commit(self: Box<Self>) -> Result<(), CommitError>;

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

#[async_trait]
pub trait RegistrationUnitOfWorkFactory: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn RegistrationUnitOfWork>, UnitOfWorkError>;
}

/// The records of one account, for reading and writing.
pub trait AccountStore: AccountReader {
    fn portfolios(&mut self) -> &mut dyn PortfolioRepository;

    fn ledger(&mut self) -> &mut dyn LedgerRepository;

    fn holdings(&mut self) -> &mut dyn HoldingRepository;
}

/// Everything a settlement writes. Only the `settlement` module can reach it, by opening
/// a [`SettlementAccess`].
pub trait SettlementStore: AccountStore {
    fn trades(&mut self) -> &mut dyn TradeRepository;
}

/// A paper account to be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewAccount {
    pub id: AccountId,
    pub user_id: UserId,
    pub created_at: OffsetDateTime,
}

#[async_trait]
pub trait NewAccountStore: Send {
    /// Stores the account and gives access to its records, which do not exist before.
    async fn insert_account(
        &mut self,
        account: NewAccount,
    ) -> Result<&mut dyn AccountStore, RepositoryError>;
}

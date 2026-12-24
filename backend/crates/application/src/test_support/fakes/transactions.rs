use std::sync::Arc;

use async_trait::async_trait;
use domain::AccountId;
use tokio::sync::OwnedMutexGuard;

use super::store::{AccountData, Shared};
use crate::SettlementAccess;
use crate::ports::{
    AccountReader, AccountStore, AccountUnitOfWork, CommitError, HoldingRepository,
    LedgerRepository, NewAccount, NewAccountStore, OrderRepository, OrderUnitOfWork,
    PortfolioRepository, RegistrationUnitOfWork, RepositoryError, SettlementStore, TradeReader,
    TradeRepository, UnitOfWorkError,
};

/// A transaction on one account. Callers see it only as one of the port traits.
///
/// Dropping it discards `data` and releases the lock; nothing else is needed to roll back.
#[derive(Debug)]
pub(super) struct InMemoryTransaction {
    pub shared: Arc<Shared>,
    /// The transaction's own copy, not visible to anyone else.
    pub data: AccountData,
    /// Set for good by the first failed operation.
    pub failed: bool,
    /// Holds the lock. Declared last, so that it is released last.
    _lock: OwnedMutexGuard<()>,
}

impl InMemoryTransaction {
    pub fn new(shared: Arc<Shared>, lock: OwnedMutexGuard<()>, data: AccountData) -> Self {
        Self {
            shared,
            data,
            failed: false,
            _lock: lock,
        }
    }

    fn finish(self) -> Result<(), CommitError> {
        if self.failed {
            return Err(CommitError::RolledBack);
        }
        let Self { shared, data, .. } = &self;
        shared.faults.commit(|| {
            let id = data.account.id;
            shared.committed().accounts.insert(id, data.clone());
        })
    }
}

#[async_trait]
impl OrderUnitOfWork for InMemoryTransaction {
    fn account_id(&self) -> AccountId {
        self.data.account.id
    }

    fn orders(&mut self) -> &mut dyn OrderRepository {
        self
    }

    fn trade_history(&mut self) -> &mut dyn TradeReader {
        self
    }

    fn account(&mut self) -> &mut dyn AccountReader {
        self
    }

    fn settlement(&mut self) -> SettlementAccess<'_> {
        SettlementAccess::new(self)
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.finish()
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

#[async_trait]
impl AccountUnitOfWork for InMemoryTransaction {
    fn account_id(&self) -> AccountId {
        self.data.account.id
    }

    fn store(&mut self) -> &mut dyn AccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.finish()
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

impl AccountStore for InMemoryTransaction {
    fn portfolios(&mut self) -> &mut dyn PortfolioRepository {
        self
    }

    fn ledger(&mut self) -> &mut dyn LedgerRepository {
        self
    }

    fn holdings(&mut self) -> &mut dyn HoldingRepository {
        self
    }
}

impl SettlementStore for InMemoryTransaction {
    fn trades(&mut self) -> &mut dyn TradeRepository {
        self
    }
}

/// The transaction of a registration. Has no account until one is inserted.
#[derive(Debug)]
pub(super) struct InMemoryRegistration {
    shared: Arc<Shared>,
    account: Option<InMemoryTransaction>,
    failed: bool,
}

impl InMemoryRegistration {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            account: None,
            failed: false,
        }
    }

    async fn insert(&mut self, account: NewAccount) -> Result<(), RepositoryError> {
        self.shared.faults.operation()?;
        if self.account.is_some() {
            return Err(RepositoryError::Duplicate);
        }
        let lock = self.shared.lock_registration().await?;
        {
            let committed = self.shared.committed();
            if !committed.users.contains(&account.user_id) {
                return Err(RepositoryError::MissingReference);
            }
            let taken = |a: &AccountData| {
                a.account.id == account.id || a.account.user_id == account.user_id
            };
            if committed.accounts.values().any(taken) {
                return Err(RepositoryError::Duplicate);
            }
        }
        let shared = Arc::clone(&self.shared);
        let data = AccountData::new(account);
        self.account = Some(InMemoryTransaction::new(shared, lock, data));
        Ok(())
    }
}

#[async_trait]
impl NewAccountStore for InMemoryRegistration {
    async fn insert_account(
        &mut self,
        account: NewAccount,
    ) -> Result<&mut dyn AccountStore, RepositoryError> {
        let inserted = self.insert(account).await;
        self.failed |= inserted.is_err();
        inserted?;
        match &mut self.account {
            Some(transaction) => Ok(transaction),
            None => Err(RepositoryError::Unavailable),
        }
    }
}

#[async_trait]
impl RegistrationUnitOfWork for InMemoryRegistration {
    fn new_account(&mut self) -> &mut dyn NewAccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        if self.failed {
            return Err(CommitError::RolledBack);
        }
        match self.account {
            Some(transaction) => transaction.finish(),
            None => Ok(()),
        }
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

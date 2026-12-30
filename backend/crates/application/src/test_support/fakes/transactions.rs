use std::sync::Arc;

use async_trait::async_trait;
use domain::{AccountId, CodePurpose};
use tokio::sync::OwnedMutexGuard;

use super::store::{AccountData, RegisteredUser, Shared};
use crate::SettlementAccess;
use crate::ports::{
    AccountReader, AccountStore, AccountUnitOfWork, CommitError, HoldingRepository,
    LedgerRepository, NewAccount, NewAccountStore, NewCode, NewSession, NewUser, NewUserRecords,
    NewUserStore, NewWatchlist, OrderRepository, OrderUnitOfWork, PortfolioRepository,
    RegistrationRecord, RegistrationUnitOfWork, RepositoryError, SettlementStore, TradeReader,
    TradeRepository, UnitOfWorkError,
};
use crate::test_support::contracts::{StoredCode, StoredCodes, StoredSession};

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

/// The transaction of a registration. Has neither user nor account until they are inserted.
#[derive(Debug)]
pub(super) struct InMemoryRegistration {
    shared: Arc<Shared>,
    user: Option<NewRecords>,
    account: Option<InMemoryTransaction>,
    /// Held from the first record on. Moves to the account once there is one.
    lock: Option<OwnedMutexGuard<()>>,
    failed: bool,
}

/// The user of a registration and what belongs to them.
#[derive(Debug)]
struct NewRecords {
    shared: Arc<Shared>,
    data: RegisteredUser,
    failed: bool,
}

impl InMemoryRegistration {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            user: None,
            account: None,
            lock: None,
            failed: false,
        }
    }

    async fn insert_new_user(&mut self, user: &NewUser) -> Result<(), RepositoryError> {
        self.shared.faults.operation()?;
        if self.user.is_some() || self.account.is_some() {
            return Err(RepositoryError::Duplicate);
        }
        self.lock = Some(self.shared.lock_registration().await?);
        {
            let committed = self.shared.committed();
            let mut registered = committed.registered.iter().map(|r| &r.user);
            let has_address = |u: &NewUser| u.email.canonical() == user.email.canonical();
            if committed.users.contains_key(&user.id) || registered.any(has_address) {
                return Err(RepositoryError::Duplicate);
            }
        }
        self.user = Some(NewRecords {
            shared: Arc::clone(&self.shared),
            data: RegisteredUser {
                user: user.clone(),
                watchlists: Vec::new(),
                sessions: Vec::new(),
                records: Vec::new(),
                codes: Vec::new(),
            },
            failed: false,
        });
        Ok(())
    }

    async fn insert(&mut self, account: NewAccount) -> Result<(), RepositoryError> {
        self.shared.faults.operation()?;
        if self.account.is_some() {
            return Err(RepositoryError::Duplicate);
        }
        let own = self.user.as_ref().map(|records| records.data.user.id);
        if own.is_some_and(|own| own != account.user_id) {
            return Err(RepositoryError::WrongAccount);
        }
        let lock = match self.lock.take() {
            Some(lock) => lock,
            None => self.shared.lock_registration().await?,
        };
        {
            let committed = self.shared.committed();
            if own.is_none() && !committed.users.contains_key(&account.user_id) {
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

    fn has_failed(&self) -> bool {
        self.failed
            || self.user.as_ref().is_some_and(|records| records.failed)
            || self.account.as_ref().is_some_and(|account| account.failed)
    }
}

impl NewRecords {
    /// Adds one record, unless a failure is planned or something has failed before.
    fn add(&mut self, add: impl FnOnce(&mut RegisteredUser)) -> Result<(), RepositoryError> {
        if self.failed {
            return Err(RepositoryError::Unavailable);
        }
        let planned = self.shared.faults.operation();
        self.failed = planned.is_err();
        planned?;
        add(&mut self.data);
        Ok(())
    }
}

#[async_trait]
impl NewUserStore for InMemoryRegistration {
    async fn insert_user(
        &mut self,
        user: &NewUser,
    ) -> Result<&mut dyn NewUserRecords, RepositoryError> {
        let inserted = self.insert_new_user(user).await;
        self.failed |= inserted.is_err();
        inserted?;
        match &mut self.user {
            Some(records) => Ok(records),
            None => Err(RepositoryError::Unavailable),
        }
    }
}

#[async_trait]
impl NewUserRecords for NewRecords {
    async fn insert_watchlist(&mut self, watchlist: &NewWatchlist) -> Result<(), RepositoryError> {
        self.add(|user| user.watchlists.push(*watchlist))
    }

    async fn insert_session(&mut self, session: &NewSession) -> Result<(), RepositoryError> {
        self.add(|user| user.sessions.push(session.clone()))
    }

    async fn insert_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.add(|user| user.codes.push(*code))
    }

    async fn record_registration(
        &mut self,
        record: &RegistrationRecord,
    ) -> Result<(), RepositoryError> {
        self.add(|user| user.records.push(record.clone()))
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
    fn new_user(&mut self) -> &mut dyn NewUserStore {
        self
    }

    fn new_account(&mut self) -> &mut dyn NewAccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        if self.has_failed() {
            return Err(CommitError::RolledBack);
        }
        self.shared.faults.commit(|| {
            let mut committed = self.shared.committed();
            if let Some(NewRecords { data, .. }) = &self.user {
                let mut user = StoredCodes::new(data.user.password_hash.reveal());
                let codes = data.codes.iter();
                user.codes = codes
                    .map(|code| StoredCode::new(CodePurpose::VerifyEmail, code))
                    .collect();
                committed.users.insert(data.user.id, user);
                committed.registered.push(data.clone());
                for session in &data.sessions {
                    let stored = StoredSession::new(data.user.id, session);
                    committed.sessions.insert(session.id, stored);
                }
            }
            if let Some(InMemoryTransaction { data, .. }) = &self.account {
                committed.accounts.insert(data.account.id, data.clone());
            }
        })
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

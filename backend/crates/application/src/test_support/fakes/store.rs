use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    AccountId, Balances, Holding, InstrumentId, LedgerEntry, OrderEvent, OrderId, OrderStatus,
    PasswordHash, Portfolio, PortfolioId, SecurityId, SessionId, Trade, UserId,
};
use time::OffsetDateTime;
use tokio::sync::{OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};

use super::faults::{CommitFault, Faults};
use super::transactions::{InMemoryRegistration, InMemoryTransaction};
use crate::UserProfile;
use crate::ports::{
    AccountError, AccountPersistence, AccountUnitOfWork, NewAccount, NewCode, NewSession, NewUser,
    NewWatchlist, OrderUnitOfWork, RegistrationRecord, RegistrationUnitOfWork,
    RegistrationUnitOfWorkFactory, RepositoryError, StoredOrder, UnitOfWorkError, UserReader,
};
use crate::test_support::contracts::{StoredCodes, StoredEntry, StoredSession};
use crate::test_support::samples::PREPARED_HASH;

/// An in-memory stand-in for the database. Clones share the same data.
///
/// Gives out transactions only as the port traits, and offers no other way to write
/// account data, so it does not weaken who may write what.
///
/// A transaction works on its own copy of one account and replaces the committed data in a
/// single step. Differences from PostgreSQL:
///
/// - Registrations wait for each other even if they are for different users.
/// - An ID used twice by two open transactions of different accounts is not noticed.
#[derive(Debug, Clone)]
pub struct InMemoryStore(pub(super) Arc<Shared>);

#[derive(Debug)]
pub(super) struct Shared {
    committed: Mutex<Committed>,
    account_locks: Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
    session_locks: Mutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    user_locks: Mutex<HashMap<UserId, Arc<RwLock<()>>>>,
    registration_lock: Arc<tokio::sync::Mutex<()>>,
    lock_limit: Duration,
    pub faults: Faults,
}

/// What every reader sees.
#[derive(Debug, Default)]
pub(super) struct Committed {
    /// What can change about a user, and their codes.
    pub users: HashMap<UserId, StoredCodes>,
    pub listings: HashMap<InstrumentId, SecurityId>,
    pub accounts: HashMap<AccountId, AccountData>,
    /// Those that a registration stored. Their IDs are also in `users`.
    pub registered: Vec<RegisteredUser>,
    pub sessions: HashMap<SessionId, StoredSession>,
    /// The audit entries that outlived their sessions or users.
    pub outliving: Vec<StoredEntry>,
    /// What the clean-up takes for the present. Nothing is old before a test sets it.
    pub now: Option<OffsetDateTime>,
}

/// Everything that a registration stored for one user, except the account.
#[derive(Debug, Clone)]
pub struct RegisteredUser {
    pub user: NewUser,
    pub watchlists: Vec<NewWatchlist>,
    pub sessions: Vec<NewSession>,
    pub records: Vec<RegistrationRecord>,
    pub codes: Vec<NewCode>,
}

/// Everything stored for one account.
#[derive(Debug, Clone)]
pub(super) struct AccountData {
    pub account: NewAccount,
    pub portfolios: Vec<Portfolio>,
    pub ledger: Vec<LedgerEntry>,
    pub holdings: Vec<Holding>,
    pub orders: Vec<StoredOrder>,
    pub events: Vec<OrderEvent>,
    pub trades: Vec<Trade>,
}

impl AccountData {
    pub fn new(account: NewAccount) -> Self {
        Self {
            account,
            portfolios: Vec::new(),
            ledger: Vec::new(),
            holdings: Vec::new(),
            orders: Vec::new(),
            events: Vec::new(),
            trades: Vec::new(),
        }
    }

    pub fn portfolio(&self, id: PortfolioId) -> Option<&Portfolio> {
        self.portfolios.iter().find(|p| p.data().id == id)
    }
}

impl Shared {
    pub fn committed(&self) -> MutexGuard<'_, Committed> {
        self.committed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` if the lock did not become free in time.
    async fn wait_for(&self, lock: Arc<tokio::sync::Mutex<()>>) -> Option<OwnedMutexGuard<()>> {
        tokio::time::timeout(self.lock_limit, lock.lock_owned())
            .await
            .ok()
    }

    /// `None` if the account did not become free in time.
    pub async fn lock_account(&self, id: AccountId) -> Option<OwnedMutexGuard<()>> {
        let lock = {
            let locks = self.account_locks.lock();
            let mut locks = locks.unwrap_or_else(PoisonError::into_inner);
            Arc::clone(locks.entry(id).or_default())
        };
        self.wait_for(lock).await
    }

    /// `None` if somebody has locked the session. Does not wait.
    pub fn try_lock_session(&self, id: SessionId) -> Option<OwnedMutexGuard<()>> {
        let locks = self.session_locks.lock();
        let mut locks = locks.unwrap_or_else(PoisonError::into_inner);
        let lock = Arc::clone(locks.entry(id).or_default());
        lock.try_lock_owned().ok()
    }

    pub async fn lock_session(
        &self,
        id: SessionId,
    ) -> Result<OwnedMutexGuard<()>, RepositoryError> {
        let lock = {
            let locks = self.session_locks.lock();
            let mut locks = locks.unwrap_or_else(PoisonError::into_inner);
            Arc::clone(locks.entry(id).or_default())
        };
        let guard = self.wait_for(lock).await;
        guard.ok_or(RepositoryError::Unavailable)
    }

    fn user_lock(&self, id: UserId) -> Arc<RwLock<()>> {
        let locks = self.user_locks.lock();
        let mut locks = locks.unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(id).or_default())
    }

    /// Waits for everybody who has locked the user or shares them.
    pub async fn lock_user(
        &self,
        id: UserId,
    ) -> Result<OwnedRwLockWriteGuard<()>, RepositoryError> {
        let lock = self.user_lock(id).write_owned();
        let guard = tokio::time::timeout(self.lock_limit, lock).await;
        guard.map_err(|_| RepositoryError::Unavailable)
    }

    /// Several can share a user, but nobody can lock them meanwhile.
    pub async fn share_user(
        &self,
        id: UserId,
    ) -> Result<OwnedRwLockReadGuard<()>, RepositoryError> {
        let lock = self.user_lock(id).read_owned();
        let guard = tokio::time::timeout(self.lock_limit, lock).await;
        guard.map_err(|_| RepositoryError::Unavailable)
    }

    /// The first user that a registration stored and that fits.
    pub fn profile(&self, is_wanted: impl Fn(&UserProfile) -> bool) -> Option<UserProfile> {
        let committed = self.committed();
        let mut users = committed.registered.iter().map(|r| {
            let user = committed.users.get(&r.user.id);
            profile_of(&r.user, user.is_some_and(|user| user.verified_at.is_some()))
        });
        users.find(is_wanted)
    }

    pub async fn lock_registration(&self) -> Result<OwnedMutexGuard<()>, RepositoryError> {
        self.wait_for(Arc::clone(&self.registration_lock))
            .await
            .ok_or(RepositoryError::Unavailable)
    }
}

impl InMemoryStore {
    /// An empty store. A transaction that waits longer than `lock_limit` for an account
    /// fails with `AccountBusy`.
    pub fn new(lock_limit: Duration) -> Self {
        Self(Arc::new(Shared {
            committed: Mutex::default(),
            account_locks: Mutex::default(),
            session_locks: Mutex::default(),
            user_locks: Mutex::default(),
            registration_lock: Arc::default(),
            lock_limit,
            faults: Faults::default(),
        }))
    }

    pub fn lock_limit(&self) -> Duration {
        self.0.lock_limit
    }

    /// Adds a user, whom an account needs.
    pub fn add_user(&self, id: UserId) {
        let user = StoredCodes::new(PREPARED_HASH);
        self.0.committed().users.insert(id, user);
    }

    /// Adds a listing, which orders and trades need, and its security.
    pub fn add_listing(&self, id: InstrumentId, security_id: SecurityId) {
        self.0.committed().listings.insert(id, security_id);
    }

    /// Every user that a registration stored.
    pub fn registered(&self) -> Vec<RegisteredUser> {
        self.0.committed().registered.clone()
    }

    /// Everything about a session, whether it is live or not.
    pub fn session(&self, id: SessionId) -> Option<StoredSession> {
        self.0.committed().sessions.get(&id).cloned()
    }

    /// Everything about every session.
    pub fn sessions(&self) -> Vec<StoredSession> {
        self.0.committed().sessions.values().cloned().collect()
    }

    /// The codes of a user, and what can change about them.
    pub fn codes(&self, id: UserId) -> Option<StoredCodes> {
        self.0.committed().users.get(&id).cloned()
    }

    /// Every audit entry, in the order of their IDs.
    pub fn entries(&self) -> Vec<StoredEntry> {
        self.0.committed().entries()
    }

    /// The time by which the clean-up decides what is old.
    pub fn set_time(&self, now: OffsetDateTime) {
        self.0.committed().now = Some(now);
    }

    /// Changes the password of a user directly.
    pub fn set_password_hash(&self, id: UserId, hash: &str) {
        if let Some(user) = self.0.committed().users.get_mut(&id) {
            hash.clone_into(&mut user.password_hash);
        }
    }

    /// What the next login compares a password with.
    pub fn password_hash(&self, id: UserId) -> Option<PasswordHash> {
        let user = self.codes(id)?;
        Some(PasswordHash::from_stored(user.password_hash))
    }

    /// Removes a user, as the deletion of an account will.
    pub fn remove_user(&self, id: UserId) {
        self.0.committed().users.remove(&id);
    }

    /// The accounts of a user with their portfolios and ledger entries.
    pub fn accounts_of(&self, id: UserId) -> Vec<(NewAccount, Vec<Portfolio>, Vec<LedgerEntry>)> {
        let committed = self.0.committed();
        let accounts = committed.accounts.values();
        accounts
            .filter(|a| a.account.user_id == id)
            .map(|a| (a.account, a.portfolios.clone(), a.ledger.clone()))
            .collect()
    }

    /// The committed history of an order, oldest change first.
    pub fn order_history(&self, id: OrderId) -> Vec<(Option<OrderStatus>, OrderStatus)> {
        let committed = self.0.committed();
        let events = committed.accounts.values().flat_map(|a| &a.events);
        events
            .filter(|e| e.order_id() == id)
            .map(|e| (e.from(), e.to()))
            .collect()
    }

    /// The next attempt to start a transaction fails.
    pub fn fail_next_begin(&self) {
        self.0.faults.plan_begin();
    }

    /// One repository operation fails with `Unavailable`, after this many more have
    /// succeeded.
    pub fn fail_operation_after(&self, successes: usize) {
        self.0.faults.plan_operation(successes);
    }

    /// The next commit that would succeed returns `OutcomeUnknown` instead.
    pub fn lose_next_commit(&self, fault: CommitFault) {
        self.0.faults.plan_commit(fault);
    }

    async fn begin(&self, id: AccountId) -> Result<InMemoryTransaction, AccountError> {
        if self.0.faults.begin() {
            return Err(RepositoryError::Unavailable.into());
        }
        if !self.0.committed().accounts.contains_key(&id) {
            return Err(AccountError::NotFound);
        }
        let guard = self.0.lock_account(id).await;
        let guard = guard.ok_or(AccountError::AccountBusy)?;
        // Copied only now: what was committed while waiting must be visible.
        let data = self.0.committed().accounts.get(&id).cloned();
        let data = data.ok_or(AccountError::NotFound)?;
        Ok(InMemoryTransaction::new(Arc::clone(&self.0), guard, data))
    }

    fn read<T>(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
        read: impl FnOnce(&AccountData, &Portfolio) -> T,
    ) -> Result<T, AccountError> {
        let committed = self.0.committed();
        let account = committed.accounts.get(&account_id);
        let account = account.ok_or(AccountError::NotFound)?;
        let portfolio = account.portfolio(portfolio_id);
        Ok(read(account, portfolio.ok_or(AccountError::NotFound)?))
    }
}

#[async_trait]
impl AccountPersistence for InMemoryStore {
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
        self.read(account_id, portfolio_id, |_, p| p.data().balances)
    }

    async fn read_holdings(
        &self,
        account_id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        self.read(account_id, portfolio_id, |account, _| {
            let holdings = account.holdings.iter();
            holdings
                .filter(|h| h.data().portfolio_id == portfolio_id)
                .cloned()
                .collect()
        })
    }
}

#[async_trait]
impl UserReader for InMemoryStore {
    async fn find_profile(&self, id: UserId) -> Result<Option<UserProfile>, RepositoryError> {
        self.0.faults.operation()?;
        Ok(self.0.profile(|user| user.id == id))
    }
}

fn profile_of(user: &NewUser, is_email_verified: bool) -> UserProfile {
    UserProfile {
        id: user.id,
        email: user.email.clone(),
        is_email_verified,
        name: user.name.clone(),
        created_at: user.created_at,
    }
}

#[async_trait]
impl RegistrationUnitOfWorkFactory for InMemoryStore {
    async fn begin(&self) -> Result<Box<dyn RegistrationUnitOfWork>, UnitOfWorkError> {
        if self.0.faults.begin() {
            return Err(UnitOfWorkError::Unavailable);
        }
        Ok(Box::new(InMemoryRegistration::new(Arc::clone(&self.0))))
    }
}

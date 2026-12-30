use application::SettlementAccess;
use application::ports::{
    AccountError, AccountReader, AccountStore, AccountUnitOfWork, CommitError, HoldingRepository,
    LedgerRepository, NewAccount, NewAccountStore, NewCode, NewSession, NewUser, NewUserRecords,
    NewUserStore, NewWatchlist, OrderRepository, OrderUnitOfWork, PortfolioRepository,
    RegistrationRecord, RegistrationUnitOfWork, RepositoryError, SettlementStore, TradeReader,
    TradeRepository, UnitOfWorkError,
};
use async_trait::async_trait;
use domain::{AccountId, CodePurpose, UserId};
use sqlx::PgConnection;

use super::codes::insert_code;
use super::error::{Failure, LOCK_TIMEOUT, code};
use super::repositories::insert_account;
use super::session::Session;
use super::users::{insert_audit_entry, insert_session, insert_user, insert_watchlist};

/// A transaction on one account, which is locked or was created by it. Callers see it only
/// as one of the port traits.
pub(super) struct AccountTransaction {
    pub session: Session,
    pub account_id: AccountId,
}

impl AccountTransaction {
    /// Waits for the account and locks it until the transaction ends.
    ///
    /// The statement must not read anything else. After waiting, PostgreSQL reads only the
    /// locked row again; everything that is joined to it would be outdated.
    pub async fn lock(mut session: Session, account_id: AccountId) -> Result<Self, AccountError> {
        let id = account_id.as_uuid();
        let locked = session
            .lock(async |connection| {
                sqlx::query_scalar!("SELECT id FROM accounts WHERE id = $1 FOR UPDATE", id)
                    .fetch_optional(connection)
                    .await
            })
            .await;
        let error = match locked {
            Ok(Some(_)) => {
                return Ok(Self {
                    session,
                    account_id,
                });
            }
            Ok(None) => AccountError::NotFound,
            Err(Failure::Database(error)) if code(&error).as_deref() == Some(LOCK_TIMEOUT) => {
                AccountError::AccountBusy
            }
            Err(failure) => failure.explain("lock an account").into(),
        };
        // The caller gets the reason above. PostgreSQL rolls back in any case.
        let _ = session.rollback().await;
        Err(error)
    }
}

#[async_trait]
impl OrderUnitOfWork for AccountTransaction {
    fn account_id(&self) -> AccountId {
        self.account_id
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
        self.session.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        self.session.rollback().await
    }
}

#[async_trait]
impl AccountUnitOfWork for AccountTransaction {
    fn account_id(&self) -> AccountId {
        self.account_id
    }

    fn store(&mut self) -> &mut dyn AccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.session.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        self.session.rollback().await
    }
}

impl AccountStore for AccountTransaction {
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

impl SettlementStore for AccountTransaction {
    fn trades(&mut self) -> &mut dyn TradeRepository {
        self
    }
}

/// The transaction of a registration. Nothing is locked: nobody else sees the new records
/// before the commit.
pub(super) struct RegistrationTransaction {
    state: State,
    /// The user that this transaction has stored.
    user_id: Option<UserId>,
}

enum State {
    WithoutAccount(Session),
    WithAccount(AccountTransaction),
    /// Only while the state changes, which nothing can interrupt.
    Changing,
}

impl State {
    fn into_session(self) -> Option<Session> {
        match self {
            Self::WithoutAccount(session) => Some(session),
            Self::WithAccount(transaction) => Some(transaction.session),
            Self::Changing => None,
        }
    }
}

impl RegistrationTransaction {
    pub fn new(session: Session) -> Self {
        Self {
            state: State::WithoutAccount(session),
            user_id: None,
        }
    }

    const fn session(&mut self) -> Result<&mut Session, RepositoryError> {
        match &mut self.state {
            State::WithoutAccount(session) => Ok(session),
            State::WithAccount(transaction) => Ok(&mut transaction.session),
            State::Changing => Err(RepositoryError::Unavailable),
        }
    }

    /// Runs an operation for the user of this transaction.
    async fn for_user(
        &mut self,
        name: &'static str,
        operation: impl AsyncFnOnce(&mut PgConnection, UserId) -> Result<(), Failure>,
    ) -> Result<(), RepositoryError> {
        let user_id = self.user_id;
        let session = self.session()?;
        // Cannot happen: only `insert_user` hands out these operations.
        let Some(user_id) = user_id else {
            return session.refuse(RepositoryError::MissingReference);
        };
        session
            .run(name, async |c: &mut _| operation(c, user_id).await)
            .await
    }
}

#[async_trait]
impl NewUserStore for RegistrationTransaction {
    async fn insert_user(
        &mut self,
        user: &NewUser,
    ) -> Result<&mut dyn NewUserRecords, RepositoryError> {
        let is_first = self.user_id.is_none() && matches!(self.state, State::WithoutAccount(_));
        let session = self.session()?;
        if !is_first {
            return session.refuse(RepositoryError::Duplicate);
        }
        let insert = async |c: &mut _| insert_user(c, user).await;
        session.run("insert a user", insert).await?;
        self.user_id = Some(user.id);
        Ok(self)
    }
}

#[async_trait]
impl NewUserRecords for RegistrationTransaction {
    async fn insert_watchlist(&mut self, watchlist: &NewWatchlist) -> Result<(), RepositoryError> {
        let insert = async |c: &mut _, user| insert_watchlist(c, user, watchlist).await;
        self.for_user("insert a watchlist", insert).await
    }

    async fn insert_session(&mut self, session: &NewSession) -> Result<(), RepositoryError> {
        let insert = async |c: &mut _, user| insert_session(c, user, session).await;
        self.for_user("insert a session", insert).await
    }

    async fn insert_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        let purpose = CodePurpose::VerifyEmail;
        let insert = async |c: &mut _, user| insert_code(c, user, purpose, code).await;
        self.for_user("insert a code", insert).await
    }

    async fn record_registration(
        &mut self,
        record: &RegistrationRecord,
    ) -> Result<(), RepositoryError> {
        let insert = async |c: &mut _, user| insert_audit_entry(c, user, record).await;
        self.for_user("record a registration", insert).await
    }
}

#[async_trait]
impl NewAccountStore for RegistrationTransaction {
    async fn insert_account(
        &mut self,
        account: NewAccount,
    ) -> Result<&mut dyn AccountStore, RepositoryError> {
        let is_foreign = self.user_id.is_some_and(|id| id != account.user_id);
        match &mut self.state {
            State::WithoutAccount(session) if is_foreign => {
                return session.refuse(RepositoryError::WrongAccount);
            }
            State::WithoutAccount(session) => {
                let insert = async |c: &mut _| insert_account(c, account).await;
                session.run("insert an account", insert).await?;
            }
            State::WithAccount(open) => return open.session.refuse(RepositoryError::Duplicate),
            State::Changing => return Err(RepositoryError::Unavailable),
        }
        let before = std::mem::replace(&mut self.state, State::Changing);
        if let Some(session) = before.into_session() {
            self.state = State::WithAccount(AccountTransaction {
                session,
                account_id: account.id,
            });
        }
        match &mut self.state {
            State::WithAccount(transaction) => Ok(transaction),
            _ => Err(RepositoryError::Unavailable),
        }
    }
}

#[async_trait]
impl RegistrationUnitOfWork for RegistrationTransaction {
    fn new_user(&mut self) -> &mut dyn NewUserStore {
        self
    }

    fn new_account(&mut self) -> &mut dyn NewAccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        match self.state.into_session() {
            Some(session) => session.commit().await,
            None => Err(CommitError::RolledBack),
        }
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        match self.state.into_session() {
            Some(session) => session.rollback().await,
            None => Ok(()),
        }
    }
}

use application::SettlementAccess;
use application::ports::{
    AccountError, AccountReader, AccountStore, AccountUnitOfWork, CommitError, HoldingRepository,
    LedgerRepository, NewAccount, NewAccountStore, OrderRepository, OrderUnitOfWork,
    PortfolioRepository, RegistrationUnitOfWork, RepositoryError, SettlementStore, TradeReader,
    TradeRepository, UnitOfWorkError,
};
use async_trait::async_trait;
use domain::AccountId;

use super::error::{Failure, LOCK_TIMEOUT, code};
use super::repositories::insert_account;
use super::session::Session;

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

/// The transaction of a registration. Nothing is locked: nobody else sees the new account
/// before the commit.
pub(super) enum RegistrationTransaction {
    Started(Session),
    WithAccount(AccountTransaction),
    /// Only while the state changes, which nothing can interrupt.
    Changing,
}

impl RegistrationTransaction {
    pub fn new(session: Session) -> Self {
        Self::Started(session)
    }

    fn into_session(self) -> Option<Session> {
        match self {
            Self::Started(session) => Some(session),
            Self::WithAccount(transaction) => Some(transaction.session),
            Self::Changing => None,
        }
    }
}

#[async_trait]
impl NewAccountStore for RegistrationTransaction {
    async fn insert_account(
        &mut self,
        account: NewAccount,
    ) -> Result<&mut dyn AccountStore, RepositoryError> {
        match self {
            Self::Started(session) => {
                let insert = async |c: &mut _| insert_account(c, account).await;
                session.run("insert an account", insert).await?;
            }
            Self::WithAccount(open) => return open.session.refuse(RepositoryError::Duplicate),
            Self::Changing => return Err(RepositoryError::Unavailable),
        }
        if let Some(session) = std::mem::replace(self, Self::Changing).into_session() {
            *self = Self::WithAccount(AccountTransaction {
                session,
                account_id: account.id,
            });
        }
        match self {
            Self::WithAccount(transaction) => Ok(transaction),
            _ => Err(RepositoryError::Unavailable),
        }
    }
}

#[async_trait]
impl RegistrationUnitOfWork for RegistrationTransaction {
    fn new_account(&mut self) -> &mut dyn NewAccountStore {
        self
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        match self.into_session() {
            Some(session) => session.commit().await,
            None => Err(CommitError::RolledBack),
        }
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        match self.into_session() {
            Some(session) => session.rollback().await,
            None => Ok(()),
        }
    }
}

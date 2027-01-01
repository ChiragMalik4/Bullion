//! Used only by scripts/check-ownership.mjs, which copies it into the `application`
//! crate. Not part of Bullion.
//!
//! Stand-ins with the dependencies each use case will have. They must compile as they
//! are; each marked line is a place where a forbidden call is inserted.

use std::sync::Arc;

use domain::{
    AccountId, AuditEntryId, EmailAddress, Money, Order, OrderEvent, PasswordHash, Portfolio,
    RefreshTokenHash, SessionId, Trade, UserId,
};
use time::OffsetDateTime;

use crate::SettlementAccess;
use crate::ports::*;
use crate::settlement::ownership_probe::settle;

pub enum Failure {
    Account(AccountError),
    Repository(RepositoryError),
    Commit(CommitError),
    Begin(UnitOfWorkError),
    Session(SessionStoreError),
}

pub struct OrderStandIn {
    accounts: Arc<dyn OrderAccountAccess>,
}

impl OrderStandIn {
    pub async fn place(
        &self,
        id: AccountId,
        order: &Order,
        event: &OrderEvent,
        details: &OrderDetails,
        check: OrderCheck,
        trade: &Trade,
        portfolio: &Portfolio,
    ) -> Result<(), Failure> {
        let mut tx = self
            .accounts
            .lock_for_order(id)
            .await
            .map_err(Failure::Account)?;
        // PROBE ORDER
        tx.orders()
            .insert(order, event, details)
            .await
            .map_err(Failure::Repository)?;
        let funds = self.accounts.check_order(tx.account(), check).await;
        if funds.map_err(Failure::Account)? == FundsCheck::Sufficient {
            if let Err(error) = settle(tx.settlement(), trade, portfolio).await {
                let _ = tx.rollback().await;
                return Err(Failure::Repository(error));
            }
        }
        // PROBE BEFORE_COMMIT
        tx.commit().await.map_err(Failure::Commit)?;
        // PROBE AFTER_COMMIT
        Ok(())
    }
}

pub struct ResetStandIn {
    accounts: Arc<dyn AccountManagement>,
}

impl ResetStandIn {
    pub async fn reset(&self, id: AccountId, request: ResetRequest) -> Result<(), Failure> {
        let mut tx = self
            .accounts
            .lock_for_management(id)
            .await
            .map_err(Failure::Account)?;
        // PROBE RESET
        let reset = self.accounts.reset_portfolio(tx.store(), request).await;
        reset.map_err(Failure::Account)?;
        tx.commit().await.map_err(Failure::Commit)
    }
}

pub struct RegistrationStandIn {
    transactions: Arc<dyn RegistrationUnitOfWorkFactory>,
    accounts: Arc<dyn AccountManagement>,
}

impl RegistrationStandIn {
    pub async fn register(
        &self,
        user: &NewUser,
        watchlist: &NewWatchlist,
        session: &NewSession,
        account: NewAccount,
        capital: Money,
    ) -> Result<(), Failure> {
        let mut tx = self.transactions.begin().await.map_err(Failure::Begin)?;
        // PROBE REGISTRATION
        let own = tx.new_user().insert_user(user).await;
        let own = own.map_err(Failure::Repository)?;
        own.insert_watchlist(watchlist).await.map_err(Failure::Repository)?;
        own.insert_session(session).await.map_err(Failure::Repository)?;
        let opened = self
            .accounts
            .open_account(tx.new_account(), account, capital)
            .await;
        opened.map_err(Failure::Account)?;
        tx.commit().await.map_err(Failure::Commit)
    }
}

pub struct LoginStandIn {
    credentials: Arc<dyn CredentialReader>,
    sessions: Arc<dyn SessionStore>,
}

impl LoginStandIn {
    pub async fn login(&self, email: &EmailAddress, session: &NewSession) -> Result<(), Failure> {
        // PROBE LOGIN
        let found = self.credentials.find_credentials(email).await;
        if let Some(found) = found.map_err(Failure::Repository)? {
            let compared = &found.password_hash;
            let started = self.sessions.start(found.user.id, compared, session).await;
            let _ = started.map_err(Failure::Session)?;
        }
        Ok(())
    }
}

pub struct SessionStandIn {
    store: Arc<dyn SessionStore>,
    reader: Arc<dyn SessionReader>,
}

impl SessionStandIn {
    pub async fn refresh(
        &self,
        token: &RefreshTokenHash,
        rotation: &Rotation,
        record: &SessionRecord,
    ) -> Result<(), Failure> {
        let tx = self.store.lock_by_token(token).await;
        let Some(mut tx) = tx.map_err(Failure::Repository)? else {
            return Ok(());
        };
        // PROBE REFRESH
        let stored = if tx.state().is_token_used {
            tx.end_for_reuse(record).await
        } else {
            tx.rotate(rotation).await
        };
        stored.map_err(Failure::Repository)?;
        tx.commit().await.map_err(Failure::Commit)?;
        // PROBE AFTER_REFRESH
        Ok(())
    }

    pub async fn list(&self, query: &SessionQuery) -> Result<(), Failure> {
        // PROBE SESSIONS
        let live = self.reader.live_sessions(query).await;
        live.map(|_| ()).map_err(Failure::Repository)
    }
}

pub struct VerificationStandIn {
    store: Arc<dyn VerificationStore>,
    background: Arc<dyn Background>,
}

impl VerificationStandIn {
    pub async fn verify(&self, id: UserId, record: &CodeRecord) -> Result<(), Failure> {
        // PROBE VERIFICATION_STORE
        let tx = self.store.lock_for_verification(id).await;
        let Some(mut tx) = tx.map_err(Failure::Repository)? else {
            return Ok(());
        };
        // PROBE VERIFICATION
        tx.confirm_address(record).await.map_err(Failure::Repository)?;
        tx.commit().await.map_err(Failure::Commit)
    }

    pub async fn resend(
        &self,
        id: UserId,
        code: &NewCode,
        email: Work<Result<(), EmailSenderError>>,
    ) -> Result<(), Failure> {
        let Some(place) = self.background.reserve("req_1") else {
            return Ok(());
        };
        let tx = self.store.lock_for_verification(id).await;
        let Some(mut tx) = tx.map_err(Failure::Repository)? else {
            return Ok(());
        };
        tx.replace_code(code).await.map_err(Failure::Repository)?;
        let delivery = Delivery {
            commit: tx.commit(),
            email,
        };
        let committed = place.deliver(delivery).await;
        // PROBE AFTER_HANDOVER
        committed.map_err(Failure::Commit)
    }
}

pub struct PasswordResetStandIn {
    store: Arc<dyn ResetStore>,
}

impl PasswordResetStandIn {
    pub async fn reset(
        &self,
        email: &EmailAddress,
        hash: &PasswordHash,
        record: &CodeRecord,
    ) -> Result<(), Failure> {
        // PROBE PASSWORD_RESET_STORE
        let tx = self.store.lock_for_reset(email).await;
        let Some(mut tx) = tx.map_err(Failure::Repository)? else {
            return Ok(());
        };
        // PROBE PASSWORD_RESET
        let replaced = tx.replace_password(hash, record).await;
        replaced.map_err(Failure::Repository)?;
        tx.commit().await.map_err(Failure::Commit)
    }
}

pub struct DeletionStandIn {
    credentials: Arc<dyn OwnCredentialReader>,
    users: Arc<dyn UserDeletion>,
}

impl DeletionStandIn {
    pub async fn delete(
        &self,
        id: UserId,
        session: SessionId,
        entry: AuditEntryId,
        now: OffsetDateTime,
    ) -> Result<(), RepositoryError> {
        // PROBE DELETION
        let Some(found) = self.credentials.find_own(id).await? else {
            return Ok(());
        };
        let order = DeletionOrder {
            user_id: id,
            session_id: session,
            compared: &found.password_hash,
            entry_id: entry,
            now,
        };
        let _ = self.users.delete(&order).await;
        Ok(())
    }
}

pub struct CleanUpStandIn {
    records: Arc<dyn CleanUp>,
}

impl CleanUpStandIn {
    pub async fn run(&self) -> Result<usize, CleanUpError> {
        // PROBE CLEAN_UP
        self.records.remove_batch(OldRecords::ExpiredSessions).await
    }
}

/// What the account provider borrows from its callers.
pub async fn account_provider(
    reader: &mut dyn AccountReader,
    store: &mut dyn AccountStore,
    new_account: &mut dyn NewAccountStore,
    user: &NewUser,
    portfolio: &Portfolio,
) -> Result<(), RepositoryError> {
    reader.active_portfolio().await?;
    store.portfolios().insert(portfolio).await?;
    let _ = (&new_account, user);
    // PROBE PROVIDER
    Ok(())
}

pub fn pass_on(access: SettlementAccess<'_>) {
    // PROBE HANDLE
    drop(access);
}

//! Used only by scripts/check-ownership.mjs, which copies it into the `application`
//! crate. Not part of Bullion.
//!
//! Stand-ins with the dependencies each use case will have. They must compile as they
//! are; each marked line is a place where a forbidden call is inserted.

use std::sync::Arc;

use domain::{AccountId, Money, Order, OrderEvent, Portfolio, Trade};

use crate::SettlementAccess;
use crate::ports::*;
use crate::settlement::ownership_probe::settle;

pub enum Failure {
    Account(AccountError),
    Repository(RepositoryError),
    Commit(CommitError),
    Begin(UnitOfWorkError),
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

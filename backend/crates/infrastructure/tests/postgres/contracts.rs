//! The contract of the persistence with the real adapter. The adapter logs in as the role of
//! the server, so a missing right would be noticed as well.

use std::sync::Arc;
use std::time::Duration;

use application::ports::{
    AccountError, AccountPersistence, AccountUnitOfWork, OrderUnitOfWork,
    RegistrationUnitOfWorkFactory,
};
use application::test_support::contracts::{self, PersistenceHarness};
use async_trait::async_trait;
use domain::{AccountId, Balances, Holding, PortfolioId, UserId};
use infrastructure::{AccountLimits, Database, PostgresAccounts};
use sqlx::PgPool;
use tokio::sync::Semaphore;

use super::Access;

/// Short enough for quick tests, and long enough for a slow computer.
pub const LIMITS: AccountLimits = AccountLimits {
    lock: Duration::from_secs(1),
    answer: Duration::from_secs(12),
};

pub struct PostgresHarness {
    /// The owner of the tables, for what the server may not do.
    pub owner: PgPool,
    pub database: Database,
    pub accounts: PostgresAccounts,
    queue: Arc<Semaphore>,
}

/// Lets a few callers at a time wait for a lock in PostgreSQL; the others wait here. The
/// parallel cases start 50 tasks for the 10 connections of a server, which allows 3 s to get
/// one. On a busy computer that is too short, because in a development build each login costs
/// 0.1 to 0.3 s of computing, and a test has a single thread.
struct Queued {
    accounts: PostgresAccounts,
    queue: Arc<Semaphore>,
}

const WAITING: usize = 4;

#[async_trait]
impl AccountPersistence for Queued {
    async fn begin_for_order(
        &self,
        id: AccountId,
    ) -> Result<Box<dyn OrderUnitOfWork>, AccountError> {
        let _place = self.queue.acquire().await.unwrap();
        self.accounts.begin_for_order(id).await
    }

    async fn begin_for_management(
        &self,
        id: AccountId,
    ) -> Result<Box<dyn AccountUnitOfWork>, AccountError> {
        let _place = self.queue.acquire().await.unwrap();
        self.accounts.begin_for_management(id).await
    }

    async fn read_balances(
        &self,
        id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Balances, AccountError> {
        self.accounts.read_balances(id, portfolio_id).await
    }

    async fn read_holdings(
        &self,
        id: AccountId,
        portfolio_id: PortfolioId,
    ) -> Result<Vec<Holding>, AccountError> {
        self.accounts.read_holdings(id, portfolio_id).await
    }
}

impl PostgresHarness {
    pub async fn new(owner: PgPool) -> Self {
        let database = Access::new(&owner).connect().await;
        Self {
            accounts: database.accounts(LIMITS),
            database,
            owner,
            queue: Arc::new(Semaphore::new(WAITING)),
        }
    }
}

#[async_trait]
impl PersistenceHarness for PostgresHarness {
    fn persistence(&self) -> Arc<dyn AccountPersistence> {
        Arc::new(Queued {
            accounts: self.accounts.clone(),
            queue: Arc::clone(&self.queue),
        })
    }

    fn registration(&self) -> Arc<dyn RegistrationUnitOfWorkFactory> {
        Arc::new(self.accounts.clone())
    }

    fn lock_limit(&self) -> Duration {
        LIMITS.lock
    }

    /// The server cannot do this before registration exists.
    async fn prepare_user(&self, id: UserId) {
        let insert = sqlx::query("INSERT INTO users VALUES ($1)").bind(id.as_uuid());
        insert.execute(&self.owner).await.unwrap();
    }
}

macro_rules! run {
    ($suite:ident :: $case:ident) => {
        #[sqlx::test(migrations = "../../migrations")]
        #[ignore = "needs PostgreSQL"]
        async fn $case(pool: PgPool) {
            let harness = PostgresHarness::new(pool).await;
            contracts::in_time(contracts::$suite::$case(&harness)).await;
            harness.database.close().await;
        }
    };
}

mod account_persistence {
    use super::*;
    application::account_persistence_contract!(run);
}

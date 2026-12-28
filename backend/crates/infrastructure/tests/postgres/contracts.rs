//! The contract of the persistence with the real adapter. The adapter logs in as the role of
//! the server, so a missing right would be noticed as well.

use std::sync::Arc;
use std::time::Duration;

use application::ports::{
    AccountError, AccountPersistence, AccountProvider, AccountUnitOfWork, NewSession,
    OrderUnitOfWork, RegistrationRecord, RegistrationUnitOfWorkFactory, UserReader,
};
use application::test_support::contracts::{
    self, AccountProviderHarness, PersistenceHarness, StoredUser, UserHarness,
};
use application::test_support::fakes::{FixedClock, SequentialIds};
use application::test_support::samples::at;
use async_trait::async_trait;
use domain::{
    AccountId, AuditEntryId, Balances, Holding, PortfolioId, RefreshTokenHash, RefreshTokenId,
    SessionId, UserId, WatchlistId,
};
use infrastructure::{AccountLimits, Database, PostgresAccounts, VirtualAccountAdapter};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::Access;
use super::postponed::{skip, unless_postponed};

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
    ids: Arc<SequentialIds>,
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
    /// Logs in one after the other, before several servers compete on one thread.
    pub async fn open_connections(&self) {
        let mut open = Vec::new();
        for _ in 0..=WAITING {
            open.push(self.accounts.begin().await.unwrap());
        }
        for tx in open {
            tx.rollback().await.unwrap();
        }
    }

    pub async fn new(owner: PgPool) -> Self {
        let database = Access::new(&owner).connect().await;
        Self {
            accounts: database.accounts(LIMITS),
            database,
            owner,
            queue: Arc::new(Semaphore::new(WAITING)),
            ids: Arc::new(SequentialIds::new(u16::MAX)),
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

    /// Without the other records of a registration, which the server always stores as well.
    async fn prepare_user(&self, id: UserId) {
        let insert = "INSERT INTO users (id, email, password_hash, adult_declared_at,
                                         notice_version, notice_accepted_at, created_at)
                      VALUES ($1, $1 || '@example.com', '$argon2id$none', now(), 'draft-1',
                              now(), now())";
        let insert = sqlx::query(insert).bind(id.as_uuid());
        insert.execute(&self.owner).await.unwrap();
    }
}

#[async_trait]
impl UserHarness for PostgresHarness {
    fn users(&self) -> Arc<dyn UserReader> {
        Arc::new(self.database.users(LIMITS))
    }

    /// Read by the owner of the tables: the server has no right to see most of this.
    async fn stored_user(&self, id: UserId) -> Option<StoredUser> {
        let id = id.as_uuid();
        let user = "SELECT password_hash, notice_version FROM users WHERE id = $1";
        let user: Option<(String, String)> = sqlx::query_as(user)
            .bind(id)
            .fetch_optional(&self.owner)
            .await
            .unwrap();
        let watchlists = "SELECT id, name FROM watchlists
                          WHERE user_id = $1 AND is_default AND position = 0";
        let watchlists: Vec<(Uuid, String)> = sqlx::query_as(watchlists)
            .bind(id)
            .fetch_all(&self.owner)
            .await
            .unwrap();
        type SessionRow = (Uuid, OffsetDateTime, OffsetDateTime, Uuid, Vec<u8>);
        let sessions = "SELECT s.id, s.created_at, s.expires_at, t.id, t.token_hash
                        FROM auth_sessions s JOIN refresh_tokens t ON t.session_id = s.id
                        WHERE s.user_id = $1 AND t.issued_at = s.created_at";
        let sessions: Vec<SessionRow> = sqlx::query_as(sessions)
            .bind(id)
            .fetch_all(&self.owner)
            .await
            .unwrap();
        let records = "SELECT id, request_id, created_at FROM audit_log
                       WHERE actor_user_id = $1 AND action = 'USER_REGISTERED'";
        let records: Vec<(Uuid, String, OffsetDateTime)> = sqlx::query_as(records)
            .bind(id)
            .fetch_all(&self.owner)
            .await
            .unwrap();
        let (password_hash, notice_version) = user?;
        Some(StoredUser {
            password_hash,
            notice_version,
            watchlists: watchlists
                .into_iter()
                .map(|(id, name)| (WatchlistId::from_uuid(id), name))
                .collect(),
            sessions: sessions
                .into_iter()
                .map(|(id, created_at, expires_at, token, hash)| NewSession {
                    id: SessionId::from_uuid(id),
                    created_at,
                    expires_at,
                    refresh_token_id: RefreshTokenId::from_uuid(token),
                    refresh_token_hash: RefreshTokenHash::from_bytes(hash.try_into().unwrap()),
                })
                .collect(),
            records: records
                .into_iter()
                .map(|(id, request_id, created_at)| RegistrationRecord {
                    id: AuditEntryId::from_uuid(id),
                    request_id,
                    created_at,
                })
                .collect(),
        })
    }
}

impl AccountProviderHarness for PostgresHarness {
    fn provider(&self) -> Arc<dyn AccountProvider> {
        Arc::new(VirtualAccountAdapter::new(
            self.persistence(),
            self.ids.clone(),
            Arc::new(FixedClock::new(at(0))),
        ))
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

macro_rules! run_possible {
    ($suite:ident :: $case:ident) => {
        unless_postponed!(run, skip, $suite::$case);
    };
}

mod account_persistence {
    use super::*;
    application::account_persistence_contract!(run_possible);
    application::trading_persistence_contract!(run_possible);
    application::user_registration_contract!(run_possible);
}

mod account_provider {
    use super::*;
    application::account_provider_contract!(run_possible);
    application::account_holdings_contract!(run_possible);
}

//! The contract of the persistence with the real adapter. The adapter logs in as the role of
//! the server, so a missing right would be noticed as well.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use application::ports::{
    AccountError, AccountPersistence, AccountProvider, AccountUnitOfWork, CleanUp, CodeRecord,
    CredentialReader, NewSession, OrderUnitOfWork, OwnCredentialReader, RegistrationRecord,
    RegistrationUnitOfWorkFactory, ResetStore, SessionReader, SessionRecord, SessionStore,
    UserDeletion, UserReader, VerificationStore, WrongCode,
};
use application::test_support::contracts::{
    self, AccountProviderHarness, CleanUpHarness, CodeHarness, DeletionHarness, PersistenceHarness,
    SessionHarness, StoredCode, StoredCodes, StoredEntry, StoredSession, StoredToken, StoredUser,
    UserHarness,
};
use application::test_support::fakes::{FixedClock, SequentialIds};
use application::test_support::samples::at;
use async_trait::async_trait;
use domain::{
    AccountId, AuditEntryId, Balances, CodePurpose, DeviceLabel, EmailCodeId, Holding, PortfolioId,
    RefreshTokenHash, RefreshTokenId, SessionEndReason, SessionId, UserId, WatchlistId,
    WrongCodeId,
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
    /// How far the times of the old records have been moved.
    moved: Mutex<time::Duration>,
}

/// Lets a few callers at a time wait for a lock in PostgreSQL; the others wait here. The
/// parallel cases start 50 tasks for the 6 connections of a server, which allows 3 s to get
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
            moved: Mutex::default(),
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
        Arc::new(self.database.users())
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
        type SessionRow = (
            Uuid,
            Option<String>,
            OffsetDateTime,
            OffsetDateTime,
            Uuid,
            Vec<u8>,
        );
        let sessions = "SELECT s.id, s.device_label, s.created_at, s.expires_at, t.id, t.token_hash
                        FROM auth_sessions s JOIN refresh_tokens t ON t.session_id = s.id
                        WHERE s.user_id = $1 AND t.issued_at = s.created_at
                              AND s.last_used_at = s.created_at AND s.revoked_at IS NULL";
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
                .map(
                    |(id, label, created_at, expires_at, token, hash)| NewSession {
                        id: SessionId::from_uuid(id),
                        device_label: label.map(|label| DeviceLabel::parse(&label).unwrap()),
                        created_at,
                        expires_at,
                        refresh_token_id: RefreshTokenId::from_uuid(token),
                        refresh_token_hash: RefreshTokenHash::from_bytes(hash.try_into().unwrap()),
                    },
                )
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

#[async_trait]
impl SessionHarness for PostgresHarness {
    fn sessions(&self) -> Arc<dyn SessionStore> {
        Arc::new(self.database.sessions(LIMITS))
    }

    fn session_reader(&self) -> Arc<dyn SessionReader> {
        Arc::new(self.database.sessions(LIMITS))
    }

    fn credentials(&self) -> Arc<dyn CredentialReader> {
        Arc::new(self.database.credentials())
    }

    fn own_credentials(&self) -> Arc<dyn OwnCredentialReader> {
        Arc::new(self.database.own_credentials())
    }

    async fn stored_session(&self, id: SessionId) -> Option<StoredSession> {
        stored_session(&self.owner, id).await
    }
}

#[async_trait]
impl CodeHarness for PostgresHarness {
    fn verification(&self) -> Arc<dyn VerificationStore> {
        Arc::new(self.database.codes(LIMITS))
    }

    fn resets(&self) -> Arc<dyn ResetStore> {
        Arc::new(self.database.codes(LIMITS))
    }

    async fn stored_codes(&self, id: UserId) -> Option<StoredCodes> {
        stored_codes(&self.owner, id).await
    }
}

#[async_trait]
impl DeletionHarness for PostgresHarness {
    fn deletion(&self) -> Arc<dyn UserDeletion> {
        Arc::new(self.database.user_deletion(LIMITS))
    }

    async fn stored_entries(&self) -> Vec<StoredEntry> {
        type EntryRow = (
            Uuid,
            String,
            Option<Uuid>,
            Option<Uuid>,
            Option<String>,
            OffsetDateTime,
        );
        let entries = "SELECT id, action, actor_user_id, session_id, request_id, created_at
                       FROM audit_log ORDER BY id";
        let entries: Vec<EntryRow> = sqlx::query_as(entries)
            .fetch_all(&self.owner)
            .await
            .unwrap();
        entries
            .into_iter()
            .map(
                |(id, action, user, session, request_id, created_at)| StoredEntry {
                    id: AuditEntryId::from_uuid(id),
                    action,
                    user_id: user.map(UserId::from_uuid),
                    session_id: session.map(SessionId::from_uuid),
                    request_id,
                    created_at,
                },
            )
            .collect()
    }
}

#[async_trait]
impl CleanUpHarness for PostgresHarness {
    fn clean_up(&self) -> Arc<dyn CleanUp> {
        Arc::new(self.database.clean_up(LIMITS))
    }

    /// Only PostgreSQL's clock counts, and nobody can set it. So the owner of the tables moves
    /// the records instead, all by the same time.
    async fn let_it_be(&self, now: OffsetDateTime) {
        let clock = sqlx::query_scalar("SELECT now()");
        let clock: OffsetDateTime = clock.fetch_one(&self.owner).await.unwrap();
        let by = {
            let mut moved = self.moved.lock().unwrap();
            let before = std::mem::replace(&mut *moved, clock - now);
            *moved - before
        };
        for update in [
            "UPDATE refresh_tokens SET issued_at = issued_at + $1, used_at = used_at + $1",
            "UPDATE auth_sessions SET created_at = created_at + $1, expires_at = expires_at + $1,
                 last_used_at = last_used_at + $1, revoked_at = revoked_at + $1",
            "UPDATE email_codes SET created_at = created_at + $1, ended_at = ended_at + $1",
            "UPDATE wrong_email_codes SET attempted_at = attempted_at + $1",
        ] {
            let update = sqlx::query(update).bind(by);
            update.execute(&self.owner).await.unwrap();
        }
    }
}

/// Read by the owner of the tables: the server may not see an audit entry.
pub async fn stored_codes(owner: &PgPool, id: UserId) -> Option<StoredCodes> {
    let id = id.as_uuid();
    let purpose = |name: String| match name.as_str() {
        "VERIFY_EMAIL" => CodePurpose::VerifyEmail,
        "RESET_PASSWORD" => CodePurpose::ResetPassword,
        other => panic!("unknown purpose {other}"),
    };
    let user = "SELECT password_hash, email_verified_at FROM users WHERE id = $1";
    let user: Option<(String, Option<OffsetDateTime>)> = sqlx::query_as(user)
        .bind(id)
        .fetch_optional(owner)
        .await
        .unwrap();
    type CodeRow = (
        Uuid,
        String,
        Vec<u8>,
        OffsetDateTime,
        Option<OffsetDateTime>,
    );
    let codes = "SELECT id, purpose, code_hash, created_at, ended_at FROM email_codes
                 WHERE user_id = $1 ORDER BY id";
    let codes: Vec<CodeRow> = sqlx::query_as(codes)
        .bind(id)
        .fetch_all(owner)
        .await
        .unwrap();
    let wrong = "SELECT id, purpose, attempted_at FROM wrong_email_codes
                 WHERE user_id = $1 ORDER BY id";
    let wrong: Vec<(Uuid, String, OffsetDateTime)> = sqlx::query_as(wrong)
        .bind(id)
        .fetch_all(owner)
        .await
        .unwrap();
    let records = "SELECT action, id, request_id, created_at FROM audit_log
                   WHERE actor_user_id = $1 AND action IN ('EMAIL_VERIFIED', 'PASSWORD_RESET')
                   ORDER BY id";
    let records: Vec<(String, Uuid, String, OffsetDateTime)> = sqlx::query_as(records)
        .bind(id)
        .fetch_all(owner)
        .await
        .unwrap();
    let (password_hash, verified_at) = user?;
    Some(StoredCodes {
        password_hash,
        verified_at,
        codes: codes
            .into_iter()
            .map(|(id, name, hash, created_at, ended_at)| StoredCode {
                id: EmailCodeId::from_uuid(id),
                purpose: purpose(name),
                hash: hash.try_into().unwrap(),
                created_at,
                ended_at,
            })
            .collect(),
        wrong: wrong
            .into_iter()
            .map(|(id, name, attempted_at)| {
                let id = WrongCodeId::from_uuid(id);
                (purpose(name), WrongCode { id, attempted_at })
            })
            .collect(),
        records: records
            .into_iter()
            .map(|(action, id, request_id, created_at)| {
                let record = CodeRecord {
                    id: AuditEntryId::from_uuid(id),
                    request_id,
                    created_at,
                };
                (action, record)
            })
            .collect(),
    })
}

/// Read by the owner of the tables: the server may see neither the reason nor an audit entry.
pub async fn stored_session(owner: &PgPool, id: SessionId) -> Option<StoredSession> {
    type SessionRow = (
        Uuid,
        Option<String>,
        OffsetDateTime,
        OffsetDateTime,
        OffsetDateTime,
        Option<OffsetDateTime>,
        Option<String>,
    );
    let session = "SELECT user_id, device_label, created_at, last_used_at, expires_at, revoked_at,
                          revoke_reason
                   FROM auth_sessions WHERE id = $1";
    let session: Option<SessionRow> = sqlx::query_as(session)
        .bind(id.as_uuid())
        .fetch_optional(owner)
        .await
        .unwrap();
    type TokenRow = (Uuid, Vec<u8>, OffsetDateTime, Option<OffsetDateTime>);
    let tokens = "SELECT id, token_hash, issued_at, used_at FROM refresh_tokens
                  WHERE session_id = $1 ORDER BY id";
    let tokens: Vec<TokenRow> = sqlx::query_as(tokens)
        .bind(id.as_uuid())
        .fetch_all(owner)
        .await
        .unwrap();
    let records = "SELECT action, id, request_id, created_at FROM audit_log
                   WHERE session_id = $1 ORDER BY id";
    let records: Vec<(String, Uuid, String, OffsetDateTime)> = sqlx::query_as(records)
        .bind(id.as_uuid())
        .fetch_all(owner)
        .await
        .unwrap();
    let (user_id, label, created_at, last_used_at, expires_at, revoked_at, reason) = session?;
    let reason = reason.map(|reason| match reason.as_str() {
        "LOGOUT" => SessionEndReason::Logout,
        "USER_REVOKED" => SessionEndReason::UserRevoked,
        "TOKEN_REUSE" => SessionEndReason::TokenReuse,
        "PASSWORD_RESET" => SessionEndReason::PasswordReset,
        other => panic!("unknown reason {other}"),
    });
    Some(StoredSession {
        user_id: UserId::from_uuid(user_id),
        device_label: label.map(|label| DeviceLabel::parse(&label).unwrap()),
        created_at,
        last_used_at,
        expires_at,
        end: reason.zip(revoked_at),
        tokens: tokens
            .into_iter()
            .map(|(id, hash, issued_at, used_at)| StoredToken {
                id: RefreshTokenId::from_uuid(id),
                hash: RefreshTokenHash::from_bytes(hash.try_into().unwrap()),
                issued_at,
                used_at,
            })
            .collect(),
        records: records
            .into_iter()
            .map(|(action, id, request_id, created_at)| {
                let record = SessionRecord {
                    id: AuditEntryId::from_uuid(id),
                    request_id,
                    created_at,
                };
                (action, record)
            })
            .collect(),
    })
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
    application::session_persistence_contract!(run_possible);
    application::code_persistence_contract!(run_possible);
    application::user_deletion_contract!(run_possible);
    application::clean_up_contract!(run_possible);
}

mod account_provider {
    use super::*;
    application::account_provider_contract!(run_possible);
    application::account_holdings_contract!(run_possible);
}

//! Codes sent by email, wrong attempts, and what a right code changes (ADR-0010).
//!
//! Every transaction locks the row of its user first. The lock is `FOR NO KEY UPDATE`: `FOR
//! UPDATE` would also stop the audit entry of a session that ends at the same moment, whose
//! transaction may hold a session that a reset then waits for. That would be a deadlock.

use application::UserProfile;
use application::ports::{
    CodeRecord, CodeState, CommitError, NewCode, RepositoryError, ResetStore, ResetUnitOfWork,
    UnitOfWorkError, VerificationStore, VerificationUnitOfWork, WrongCode,
};
use async_trait::async_trait;
use domain::{
    ActiveCode, CodeHash, CodeHistory, CodePurpose, EMAILS_THAT_COUNT, EmailAddress, PasswordHash,
    SessionEndReason, UserId,
};
use sqlx::{PgConnection, PgPool};

use super::super::Database;
use super::AccountLimits;
use super::error::{Failure, one_row};
use super::session::Session;
use super::sessions::reason_name;
use super::users::read_profile;

/// Stores and reads the codes of users. Reaches no account.
#[derive(Clone)]
pub struct PostgresCodes {
    transactions: PgPool,
    limits: AccountLimits,
}

impl Database {
    pub fn codes(&self, limits: AccountLimits) -> PostgresCodes {
        PostgresCodes {
            transactions: self.transactions.clone(),
            limits,
        }
    }
}

const fn purpose_name(purpose: CodePurpose) -> &'static str {
    match purpose {
        CodePurpose::VerifyEmail => "VERIFY_EMAIL",
        CodePurpose::ResetPassword => "RESET_PASSWORD",
    }
}

/// Whom a transaction is about.
#[derive(Clone, Copy)]
enum Whom<'a> {
    User(UserId),
    Address(&'a EmailAddress),
}

/// `None` if there is no such user. Reads nothing else: after waiting, PostgreSQL looks again
/// only at the locked row.
async fn lock_user(
    connection: &mut PgConnection,
    whom: Whom<'_>,
) -> Result<Option<UserId>, Failure> {
    let id = match whom {
        Whom::User(id) => {
            sqlx::query_scalar!(
                "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
                id.as_uuid()
            )
            .fetch_optional(connection)
            .await?
        }
        Whom::Address(email) => {
            sqlx::query_scalar!(
                r#"SELECT id FROM users WHERE lower(email COLLATE "C") = $1 FOR NO KEY UPDATE"#,
                email.canonical()
            )
            .fetch_optional(connection)
            .await?
        }
    };
    Ok(id.map(UserId::from_uuid))
}

/// How many rows a statement returns at most.
fn at_most(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

async fn read_codes(
    connection: &mut PgConnection,
    user_id: UserId,
    purpose: CodePurpose,
) -> Result<CodeState, Failure> {
    let (user_id, purpose) = (user_id.as_uuid(), purpose_name(purpose));
    let active = sqlx::query!(
        "SELECT code_hash, created_at FROM email_codes
         WHERE user_id = $1 AND purpose = $2 AND ended_at IS NULL",
        user_id,
        purpose
    )
    .fetch_optional(&mut *connection)
    .await?;
    let active = active.map(|row| {
        // The table refuses any other length.
        let hash = <[u8; 32]>::try_from(row.code_hash).map_err(|_| RepositoryError::Unavailable)?;
        Ok::<_, Failure>(ActiveCode {
            hash: CodeHash::from_bytes(hash),
            issued_at: row.created_at,
        })
    });
    let wrong = sqlx::query_scalar!(
        "SELECT attempted_at FROM wrong_email_codes
         WHERE user_id = $1 AND purpose = $2 ORDER BY attempted_at DESC LIMIT $3",
        user_id,
        purpose,
        at_most(CodeHistory::WRONG_THAT_COUNT)
    )
    .fetch_all(&mut *connection)
    .await?;
    let emails = sqlx::query_scalar!(
        "SELECT created_at FROM email_codes
         WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
        user_id,
        at_most(EMAILS_THAT_COUNT)
    )
    .fetch_all(connection)
    .await?;
    Ok(CodeState {
        history: CodeHistory::from_stored(active.transpose()?, wrong),
        emails,
    })
}

pub(super) async fn insert_code(
    connection: &mut PgConnection,
    user_id: UserId,
    purpose: CodePurpose,
    code: &NewCode,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO email_codes (id, user_id, purpose, code_hash, created_at)
         VALUES ($1, $2, $3, $4, $5)",
        code.id.as_uuid(),
        user_id.as_uuid(),
        purpose_name(purpose),
        code.hash.as_bytes(),
        code.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Returns how many codes this ended: none or one.
async fn end_code(
    connection: &mut PgConnection,
    user_id: UserId,
    purpose: CodePurpose,
    at: time::OffsetDateTime,
) -> Result<u64, Failure> {
    let ended = sqlx::query!(
        "UPDATE email_codes SET ended_at = $3
         WHERE user_id = $1 AND purpose = $2 AND ended_at IS NULL",
        user_id.as_uuid(),
        purpose_name(purpose),
        at
    )
    .execute(connection)
    .await?;
    Ok(ended.rows_affected())
}

async fn insert_record(
    connection: &mut PgConnection,
    user_id: UserId,
    action: &'static str,
    record: &CodeRecord,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO audit_log (id, actor_user_id, action, request_id, created_at)
         VALUES ($1, $2, $3, $4, $5)",
        record.id.as_uuid(),
        user_id.as_uuid(),
        action,
        record.request_id,
        record.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// A transaction on one locked user. Callers see it only as one of the two port traits, each of
/// which has its own purpose.
struct CodeTransaction {
    transaction: Session,
    user: UserProfile,
    purpose: CodePurpose,
    codes: CodeState,
}

impl PostgresCodes {
    async fn lock(
        &self,
        whom: Whom<'_>,
        purpose: CodePurpose,
    ) -> Result<Option<Box<CodeTransaction>>, RepositoryError> {
        let mut transaction = Session::begin(&self.transactions, self.limits).await?;
        let lock = async |c: &mut PgConnection| {
            let Some(id) = lock_user(c, whom).await? else {
                return Ok(None);
            };
            // Cannot be missing: nobody can delete a user who is locked.
            let user = read_profile(c, id)
                .await?
                .ok_or(RepositoryError::NotFound)?;
            Ok(Some((user, read_codes(c, id, purpose).await?)))
        };
        match transaction.run("lock a user", lock).await {
            Ok(Some((user, codes))) => Ok(Some(Box::new(CodeTransaction {
                transaction,
                user,
                purpose,
                codes,
            }))),
            other => {
                // The caller gets the reason. PostgreSQL rolls back in any case.
                let _ = transaction.rollback().await;
                other.map(|_| None)
            }
        }
    }
}

impl CodeTransaction {
    async fn store_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        let (id, purpose) = (self.user.id, self.purpose);
        let replace = async |c: &mut PgConnection| {
            end_code(c, id, purpose, code.created_at).await?;
            insert_code(c, id, purpose, code).await
        };
        self.transaction.run("replace a code", replace).await
    }

    async fn store_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        let (id, purpose) = (self.user.id, self.purpose);
        let insert = async |c: &mut PgConnection| {
            sqlx::query!(
                "INSERT INTO wrong_email_codes (id, user_id, purpose, attempted_at)
                 VALUES ($1, $2, $3, $4)",
                attempt.id.as_uuid(),
                id.as_uuid(),
                purpose_name(purpose),
                attempt.attempted_at
            )
            .execute(c)
            .await?;
            Ok(())
        };
        self.transaction.run("count a wrong code", insert).await
    }
}

async fn confirm_address(
    connection: &mut PgConnection,
    user_id: UserId,
    record: &CodeRecord,
) -> Result<(), Failure> {
    let at = record.created_at;
    one_row(end_code(connection, user_id, CodePurpose::VerifyEmail, at).await?)?;
    let verified = sqlx::query!(
        "UPDATE users SET email_verified_at = $2 WHERE id = $1 AND email_verified_at IS NULL",
        user_id.as_uuid(),
        at
    )
    .execute(&mut *connection)
    .await?;
    one_row(verified.rows_affected())?;
    insert_record(connection, user_id, "EMAIL_VERIFIED", record).await
}

async fn replace_password(
    connection: &mut PgConnection,
    user_id: UserId,
    hash: &PasswordHash,
    record: &CodeRecord,
) -> Result<(), Failure> {
    let at = record.created_at;
    one_row(end_code(connection, user_id, CodePurpose::ResetPassword, at).await?)?;
    let replaced = sqlx::query!(
        "UPDATE users SET password_hash = $2 WHERE id = $1",
        user_id.as_uuid(),
        hash.reveal()
    )
    .execute(&mut *connection)
    .await?;
    one_row(replaced.rows_affected())?;
    // In the same order as every other transaction locks sessions. Those that have expired are
    // among them: with a clock that is set back they would be live again. No session can be added
    // meanwhile, because a login needs the row of the user.
    let sessions = sqlx::query_scalar!(
        "SELECT id FROM auth_sessions WHERE user_id = $1 AND revoked_at IS NULL
         ORDER BY id FOR UPDATE",
        user_id.as_uuid()
    )
    .fetch_all(&mut *connection)
    .await?;
    let ended = sqlx::query!(
        "UPDATE auth_sessions SET revoked_at = $3, revoke_reason = $4
         WHERE user_id = $1 AND id = ANY($2) AND revoked_at IS NULL",
        user_id.as_uuid(),
        &sessions,
        at,
        reason_name(SessionEndReason::PasswordReset)
    )
    .execute(&mut *connection)
    .await?;
    if usize::try_from(ended.rows_affected()) != Ok(sessions.len()) {
        return Err(RepositoryError::NotWritable.into());
    }
    insert_record(connection, user_id, "PASSWORD_RESET", record).await
}

#[async_trait]
impl VerificationStore for PostgresCodes {
    async fn lock_for_verification(
        &self,
        user_id: UserId,
    ) -> Result<Option<Box<dyn VerificationUnitOfWork>>, RepositoryError> {
        let locked = self.lock(Whom::User(user_id), CodePurpose::VerifyEmail);
        Ok(locked.await?.map(|locked| locked as _))
    }
}

#[async_trait]
impl ResetStore for PostgresCodes {
    async fn lock_for_reset(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Box<dyn ResetUnitOfWork>>, RepositoryError> {
        let locked = self.lock(Whom::Address(email), CodePurpose::ResetPassword);
        Ok(locked.await?.map(|locked| locked as _))
    }
}

#[async_trait]
impl VerificationUnitOfWork for CodeTransaction {
    fn user(&self) -> &UserProfile {
        &self.user
    }

    fn codes(&self) -> &CodeState {
        &self.codes
    }

    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.store_code(code).await
    }

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        self.store_wrong(attempt).await
    }

    async fn confirm_address(&mut self, record: &CodeRecord) -> Result<(), RepositoryError> {
        let id = self.user.id;
        let confirm = async |c: &mut _| confirm_address(c, id, record).await;
        self.transaction.run("verify an address", confirm).await
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.transaction.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        self.transaction.rollback().await
    }
}

#[async_trait]
impl ResetUnitOfWork for CodeTransaction {
    fn user_id(&self) -> UserId {
        self.user.id
    }

    fn address(&self) -> &EmailAddress {
        &self.user.email
    }

    fn codes(&self) -> &CodeState {
        &self.codes
    }

    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.store_code(code).await
    }

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        self.store_wrong(attempt).await
    }

    async fn replace_password(
        &mut self,
        hash: &PasswordHash,
        record: &CodeRecord,
    ) -> Result<(), RepositoryError> {
        let id = self.user.id;
        let replace = async |c: &mut _| replace_password(c, id, hash, record).await;
        self.transaction.run("replace a password", replace).await
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.transaction.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        self.transaction.rollback().await
    }
}

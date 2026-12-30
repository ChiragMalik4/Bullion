//! Sessions, their refresh tokens and their audit entries (ADR-0006).
//!
//! Every change locks the row of the session first, so changes of one session happen one
//! after another. Every statement about a session also names its user.

use application::ports::{
    CommitError, LiveSession, NewSession, RefreshUnitOfWork, RepositoryError, Rotation,
    SessionEnding, SessionQuery, SessionReader, SessionRecord, SessionStart, SessionStore,
    SessionStoreError, SessionToEnd, UnitOfWorkError,
};
use async_trait::async_trait;
use domain::{
    DeviceLabel, PasswordHash, RefreshState, RefreshTokenHash, SessionEndReason, SessionId, UserId,
};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;

use super::super::Database;
use super::super::reading::{READ_LIMIT, Reads};
use super::AccountLimits;
use super::error::{Failure, one_row};
use super::session::Session;
use super::users::insert_session;

/// Stores and reads the sessions of users. Reaches no account.
#[derive(Clone)]
pub struct PostgresSessions {
    transactions: PgPool,
    reads: Reads,
    limits: AccountLimits,
}

impl Database {
    pub fn sessions(&self, limits: AccountLimits) -> PostgresSessions {
        PostgresSessions {
            transactions: self.transactions.clone(),
            reads: self.reads.clone(),
            limits,
        }
    }
}

pub(super) const fn reason_name(reason: SessionEndReason) -> &'static str {
    match reason {
        SessionEndReason::Logout => "LOGOUT",
        SessionEndReason::UserRevoked => "USER_REVOKED",
        SessionEndReason::TokenReuse => "TOKEN_REUSE",
        SessionEndReason::PasswordReset => "PASSWORD_RESET",
    }
}

const fn action(reason: SessionEndReason) -> &'static str {
    match reason {
        SessionEndReason::Logout | SessionEndReason::UserRevoked => "SESSION_REVOKED",
        SessionEndReason::TokenReuse => "REFRESH_TOKEN_REUSE_DETECTED",
        SessionEndReason::PasswordReset => "PASSWORD_RESET",
    }
}

/// Shares the row of the user until the session is stored: several logins can do so at once, but
/// a new password has to wait, and will then find this session. If the password changed first,
/// PostgreSQL waits for that and then finds no such row.
async fn start_session(
    connection: &mut PgConnection,
    user_id: UserId,
    compared: &PasswordHash,
    session: &NewSession,
) -> Result<SessionStart, Failure> {
    let unchanged = sqlx::query_scalar!(
        r#"SELECT 1 AS "one!" FROM users WHERE id = $1 AND password_hash = $2 FOR SHARE"#,
        user_id.as_uuid(),
        compared.reveal()
    )
    .fetch_optional(&mut *connection)
    .await?;
    if unchanged.is_none() {
        return Ok(SessionStart::PasswordChanged);
    }
    insert_session(connection, user_id, session).await?;
    Ok(SessionStart::Started)
}

/// Ends a session that is locked and has not ended, and writes the audit entry.
async fn end_session(
    connection: &mut PgConnection,
    user_id: UserId,
    session_id: SessionId,
    reason: SessionEndReason,
    record: &SessionRecord,
) -> Result<(), Failure> {
    let ended = sqlx::query!(
        "UPDATE auth_sessions SET revoked_at = $3, revoke_reason = $4
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
        session_id.as_uuid(),
        user_id.as_uuid(),
        record.created_at,
        reason_name(reason)
    )
    .execute(&mut *connection)
    .await?;
    one_row(ended.rows_affected())?;
    sqlx::query!(
        "INSERT INTO audit_log (id, actor_user_id, action, request_id, created_at, session_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
        record.id.as_uuid(),
        user_id.as_uuid(),
        action(reason),
        record.request_id,
        record.created_at,
        session_id.as_uuid()
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// One session as it is while it is locked.
struct Locked {
    id: SessionId,
    expires_at: OffsetDateTime,
    has_ended: bool,
}

/// Locks those of the sessions that belong to the user, in the order of their IDs. After
/// waiting for a row, PostgreSQL returns its new content.
async fn lock_sessions(
    connection: &mut PgConnection,
    user_id: UserId,
    ids: &[SessionId],
) -> Result<Vec<Locked>, Failure> {
    let ids: Vec<_> = ids.iter().map(|id| id.as_uuid()).collect();
    let rows = sqlx::query!(
        r#"SELECT id, expires_at, revoked_at IS NOT NULL AS "has_ended!"
           FROM auth_sessions WHERE user_id = $1 AND id = ANY($2)
           ORDER BY id FOR UPDATE"#,
        user_id.as_uuid(),
        &ids
    )
    .fetch_all(connection)
    .await?;
    let locked = rows.into_iter().map(|row| Locked {
        id: SessionId::from_uuid(row.id),
        expires_at: row.expires_at,
        has_ended: row.has_ended,
    });
    Ok(locked.collect())
}

async fn end_chosen(
    connection: &mut PgConnection,
    user_id: UserId,
    session: SessionToEnd,
    record: &SessionRecord,
) -> Result<SessionEnding, Failure> {
    let (target, caller, reason) = match session {
        SessionToEnd::Own(id) => (id, None, SessionEndReason::Logout),
        SessionToEnd::Chosen { caller, target } => {
            (target, Some(caller), SessionEndReason::UserRevoked)
        }
    };
    let ids = [target, caller.unwrap_or(target)];
    let locked = lock_sessions(connection, user_id, &ids).await?;
    let find = |id| locked.iter().find(|session| session.id == id);
    if let Some(caller) = caller {
        let is_live = |s: &Locked| !s.has_ended && record.created_at < s.expires_at;
        if !find(caller).is_some_and(is_live) {
            return Ok(SessionEnding::CallerNotLive);
        }
    }
    match find(target) {
        None => Ok(SessionEnding::Unknown),
        Some(session) if session.has_ended => Ok(SessionEnding::HadEnded),
        Some(_) => {
            end_session(connection, user_id, target, reason, record).await?;
            Ok(SessionEnding::Ended)
        }
    }
}

#[async_trait]
impl SessionStore for PostgresSessions {
    async fn start(
        &self,
        user_id: UserId,
        compared: &PasswordHash,
        session: &NewSession,
    ) -> Result<SessionStart, SessionStoreError> {
        let mut transaction = Session::begin(&self.transactions, self.limits).await?;
        let start = async |c: &mut _| start_session(c, user_id, compared, session).await;
        let started = transaction.run("start a session", start).await;
        let is_changed = started == Ok(SessionStart::Started);
        finish(transaction, started, is_changed).await
    }

    async fn end(
        &self,
        user_id: UserId,
        session: SessionToEnd,
        record: &SessionRecord,
    ) -> Result<SessionEnding, SessionStoreError> {
        let mut transaction = Session::begin(&self.transactions, self.limits).await?;
        let end = async |c: &mut _| end_chosen(c, user_id, session, record).await;
        let ending = transaction.run("end a session", end).await;
        let is_changed = ending == Ok(SessionEnding::Ended);
        finish(transaction, ending, is_changed).await
    }

    async fn lock_by_token(
        &self,
        token: &RefreshTokenHash,
    ) -> Result<Option<Box<dyn RefreshUnitOfWork>>, RepositoryError> {
        let mut transaction = Session::begin(&self.transactions, self.limits).await?;
        let lock = async |c: &mut _| lock_by_token(c, token).await;
        match transaction.run("lock a session", lock).await {
            Ok(Some((user_id, session_id, state))) => Ok(Some(Box::new(RefreshTransaction {
                transaction,
                user_id,
                session_id,
                token: *token,
                state,
            }))),
            other => {
                // The caller gets the reason. PostgreSQL rolls back in any case.
                let _ = transaction.rollback().await;
                other.map(|_| None)
            }
        }
    }
}

/// Commits what was changed, and gives everything else back without waiting for a commit.
async fn finish<T>(
    transaction: Session,
    result: Result<T, RepositoryError>,
    is_changed: bool,
) -> Result<T, SessionStoreError> {
    if result.is_ok() && is_changed {
        transaction.commit().await?;
    } else {
        // The caller gets the reason above. PostgreSQL rolls back in any case.
        let _ = transaction.rollback().await;
    }
    Ok(result?)
}

/// Locks the session of a token, then reads both in a statement of its own. After waiting,
/// PostgreSQL looks again only at the locked row: a token that is read together with the lock
/// could still seem unused although another refresh has just used it.
async fn lock_by_token(
    connection: &mut PgConnection,
    token: &RefreshTokenHash,
) -> Result<Option<(UserId, SessionId, RefreshState)>, Failure> {
    let locked = sqlx::query_scalar!(
        "SELECT id FROM auth_sessions
         WHERE id = (SELECT session_id FROM refresh_tokens WHERE token_hash = $1)
         FOR UPDATE",
        token.as_bytes()
    )
    .fetch_optional(&mut *connection)
    .await?;
    if locked.is_none() {
        return Ok(None);
    }
    let row = sqlx::query!(
        r#"SELECT s.id, s.user_id, s.last_used_at, s.expires_at,
                  s.revoked_at IS NOT NULL AS "has_ended!", t.used_at IS NOT NULL AS "is_used!"
           FROM refresh_tokens t JOIN auth_sessions s ON s.id = t.session_id
           WHERE t.token_hash = $1"#,
        token.as_bytes()
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| {
        let state = RefreshState {
            is_token_used: row.is_used,
            has_session_ended: row.has_ended,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
        };
        let ids = (UserId::from_uuid(row.user_id), SessionId::from_uuid(row.id));
        (ids.0, ids.1, state)
    }))
}

/// A transaction on one locked session.
struct RefreshTransaction {
    transaction: Session,
    user_id: UserId,
    session_id: SessionId,
    token: RefreshTokenHash,
    state: RefreshState,
}

async fn rotate(
    connection: &mut PgConnection,
    session_id: SessionId,
    token: &RefreshTokenHash,
    rotation: &Rotation,
) -> Result<(), Failure> {
    let used = sqlx::query!(
        "UPDATE refresh_tokens SET used_at = $3
         WHERE token_hash = $1 AND session_id = $2 AND used_at IS NULL",
        token.as_bytes(),
        session_id.as_uuid(),
        rotation.issued_at
    )
    .execute(&mut *connection)
    .await?;
    one_row(used.rows_affected())?;
    sqlx::query!(
        "INSERT INTO refresh_tokens (id, session_id, token_hash, issued_at)
         VALUES ($1, $2, $3, $4)",
        rotation.token_id.as_uuid(),
        session_id.as_uuid(),
        rotation.token_hash.as_bytes(),
        rotation.issued_at
    )
    .execute(&mut *connection)
    .await?;
    let extended = sqlx::query!(
        "UPDATE auth_sessions SET last_used_at = $2, expires_at = $3
         WHERE id = $1 AND revoked_at IS NULL",
        session_id.as_uuid(),
        rotation.last_used_at,
        rotation.expires_at
    )
    .execute(connection)
    .await?;
    one_row(extended.rows_affected())
}

#[async_trait]
impl RefreshUnitOfWork for RefreshTransaction {
    fn user_id(&self) -> UserId {
        self.user_id
    }

    fn session_id(&self) -> SessionId {
        self.session_id
    }

    fn state(&self) -> RefreshState {
        self.state
    }

    async fn rotate(&mut self, rotation: &Rotation) -> Result<(), RepositoryError> {
        let (id, token) = (self.session_id, self.token);
        let rotate = async |c: &mut _| rotate(c, id, &token, rotation).await;
        self.transaction.run("exchange a token", rotate).await
    }

    async fn end_for_reuse(&mut self, record: &SessionRecord) -> Result<(), RepositoryError> {
        let (user, id) = (self.user_id, self.session_id);
        let reason = SessionEndReason::TokenReuse;
        let end = async |c: &mut _| end_session(c, user, id, reason, record).await;
        self.transaction.run("end a session after reuse", end).await
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.transaction.commit().await
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        self.transaction.rollback().await
    }
}

/// `None` if the session of the caller is not live.
async fn live_sessions(
    connection: &mut PgConnection,
    query: &SessionQuery,
) -> Result<Option<Vec<LiveSession>>, Failure> {
    let user_id = query.user_id.as_uuid();
    let is_live = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM auth_sessions
                          WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL
                                AND expires_at > $3) AS "is_live!""#,
        query.caller.as_uuid(),
        user_id,
        query.now
    )
    .fetch_one(&mut *connection)
    .await?;
    if !is_live {
        return Ok(None);
    }
    let rows = sqlx::query!(
        "SELECT id, device_label, created_at, last_used_at, expires_at
         FROM auth_sessions
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > $2
           AND ($3::timestamptz IS NULL OR (created_at, id) < ($3, $4))
         ORDER BY created_at DESC, id DESC
         LIMIT $5",
        user_id,
        query.now,
        query.after.map(|after| after.created_at),
        query.after.map(|after| after.id.as_uuid()),
        i64::from(query.limit)
    )
    .fetch_all(connection)
    .await?;
    let sessions = rows.into_iter().map(|row| {
        let label = row.device_label.as_deref().map(DeviceLabel::parse);
        Ok(LiveSession {
            id: SessionId::from_uuid(row.id),
            device_label: label.transpose()?,
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
        })
    });
    sessions.collect::<Result<_, Failure>>().map(Some)
}

#[async_trait]
impl SessionReader for PostgresSessions {
    async fn live_sessions(
        &self,
        query: &SessionQuery,
    ) -> Result<Option<Vec<LiveSession>>, RepositoryError> {
        // A record that cannot be read is no failure of the connection.
        let read = async |c: &mut _| match live_sessions(c, query).await {
            Ok(sessions) => Ok(Ok(sessions)),
            Err(Failure::Refused(reason)) => Ok(Err(reason)),
            Err(Failure::Database(error)) => Err(error),
        };
        let answer = self.reads.read(READ_LIMIT, read).await;
        answer.map_err(|error| Failure::from(error).explain("read the sessions of a user"))?
    }
}

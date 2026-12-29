use std::sync::Arc;

use domain::{
    AuditEntryId, DeviceLabel, RefreshDecision, RefreshToken, RefreshTokenHash, RefreshTokenId,
    SessionId, SessionPosition,
};
use time::OffsetDateTime;
use tracing::{error, warn};

use super::issue::Issuer;
use super::{Caller, SessionTokens};
use crate::ports::{
    AccessTokens, Clock, CommitError, IdGenerator, LiveSession, RefreshUnitOfWork, RepositoryError,
    Rotation, SecretGenerator, SessionEnding, SessionQuery, SessionReader, SessionRecord,
    SessionStore, SessionStoreError, SessionToEnd,
};

/// Why a request about sessions failed. Only after `OutcomeUnknown` something may have been
/// stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    /// The token or the session behind it is worth nothing any more. Never says why.
    Unauthenticated,
    /// The user has no such session, though somebody else may.
    UnknownSession,
    /// Nothing was changed. Trying again may help.
    Unavailable,
    /// The change was stored or not. **After a refresh, the client must never send the same
    /// token again:** it may be used up, and would then end the session.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

/// One of the user's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: SessionId,
    pub device_label: Option<DeviceLabel>,
    pub created_at: OffsetDateTime,
    /// The login or the last refresh, not the last request.
    pub last_used_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    /// Whether it is the session that asks.
    pub is_current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPage {
    pub sessions: Vec<SessionSummary>,
    /// Where the next page starts, if there is one.
    pub next: Option<SessionPosition>,
}

pub struct SessionPorts {
    pub store: Arc<dyn SessionStore>,
    pub reader: Arc<dyn SessionReader>,
    pub tokens: Arc<dyn AccessTokens>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub ids: Arc<dyn IdGenerator>,
    pub clock: Arc<dyn Clock>,
}

/// Keeps sessions alive, lists them and ends them (ADR-0006). Never repeats anything whose
/// outcome is unknown, and writes nothing else to find out.
#[derive(Clone)]
pub struct SessionService(Arc<SessionPorts>);

/// Everything new for a refresh, made before the session is locked.
struct Next {
    token: RefreshToken,
    hash: RefreshTokenHash,
    id: RefreshTokenId,
}

impl SessionService {
    pub fn new(ports: SessionPorts) -> Self {
        Self(Arc::new(ports))
    }

    /// Exchanges a refresh token. One that was used before ends its session, because somebody
    /// has a copy of it; that is stored although the request fails.
    pub async fn refresh(
        &self,
        token: &str,
        request_id: &str,
    ) -> Result<SessionTokens, SessionError> {
        let ports = &*self.0;
        let token = RefreshToken::parse(token).map_err(|_| SessionError::Unauthenticated)?;
        let next = ports.secrets.refresh_token();
        let next = next.map_err(|e| failed("make a refresh token", e))?;
        let next = Next {
            hash: ports.secrets.refresh_token_hash(&next),
            id: RefreshTokenId::from_uuid(ports.ids.new_id()),
            token: next,
        };
        let hash = ports.secrets.refresh_token_hash(&token);
        let locked = ports.store.lock_by_token(&hash).await;
        let locked = locked.map_err(|e| not_stored("lock the session", e))?;
        let tx = locked.ok_or(SessionError::Unauthenticated)?;
        // Only now: waiting for the lock takes time.
        let now = ports.clock.now();
        match tx.state().decide(now) {
            RefreshDecision::Refuse => {
                roll_back(tx).await;
                Err(SessionError::Unauthenticated)
            }
            RefreshDecision::EndForReuse => {
                let record = self.record(request_id, now);
                Err(end_for_reuse(tx, &record).await)
            }
            RefreshDecision::Rotate {
                last_used_at,
                expires_at,
            } => {
                let rotation = Rotation {
                    token_id: next.id,
                    token_hash: next.hash,
                    issued_at: now,
                    last_used_at,
                    expires_at,
                };
                self.rotate(tx, &rotation, next.token).await
            }
        }
    }

    /// Signs the access token before the commit, after which nothing can fail any more.
    async fn rotate(
        &self,
        mut tx: Box<dyn RefreshUnitOfWork>,
        rotation: &Rotation,
        token: RefreshToken,
    ) -> Result<SessionTokens, SessionError> {
        let issuer = Issuer {
            tokens: &*self.0.tokens,
            secrets: &*self.0.secrets,
            ids: &*self.0.ids,
        };
        let (user_id, session_id) = (tx.user_id(), tx.session_id());
        let (now, expires_at) = (rotation.issued_at, rotation.expires_at);
        let tokens = match issuer.sign(user_id, session_id, token, now, expires_at) {
            Ok(tokens) => tokens,
            Err(error) => {
                roll_back(tx).await;
                return Err(failed("calculate a time", error));
            }
        };
        if let Err(error) = tx.rotate(rotation).await {
            roll_back(tx).await;
            return Err(not_stored("exchange the token", error));
        }
        match tx.commit().await {
            Ok(()) => Ok(tokens),
            Err(error) => Err(not_committed(error)),
        }
    }

    /// Ends the session of the caller. It may have ended before, which is just as good.
    pub async fn logout(&self, caller: Caller, request_id: &str) -> Result<(), SessionError> {
        let own = SessionToEnd::Own(caller.session_id);
        self.end_session(caller, own, request_id).await.map(|_| ())
    }

    /// Ends one of the caller's sessions, which may be their own. One that has ended before is
    /// just as good.
    pub async fn end(
        &self,
        caller: Caller,
        target: SessionId,
        request_id: &str,
    ) -> Result<(), SessionError> {
        let chosen = SessionToEnd::Chosen {
            caller: caller.session_id,
            target,
        };
        match self.end_session(caller, chosen, request_id).await? {
            SessionEnding::Ended | SessionEnding::HadEnded => Ok(()),
            SessionEnding::Unknown => Err(SessionError::UnknownSession),
            SessionEnding::CallerNotLive => Err(SessionError::Unauthenticated),
        }
    }

    async fn end_session(
        &self,
        caller: Caller,
        session: SessionToEnd,
        request_id: &str,
    ) -> Result<SessionEnding, SessionError> {
        let record = self.record(request_id, self.0.clock.now());
        let ending = self.0.store.end(caller.user_id, session, &record).await;
        ending.map_err(|error| match error {
            SessionStoreError::OutcomeUnknown => SessionError::OutcomeUnknown,
            SessionStoreError::Repository(error) => not_stored("end the session", error),
        })
    }

    /// One page of the caller's live sessions, newest login first. Every page checks whether
    /// the session of the caller is still live.
    pub async fn list(
        &self,
        caller: Caller,
        after: Option<SessionPosition>,
        limit: u16,
    ) -> Result<SessionPage, SessionError> {
        let query = SessionQuery {
            user_id: caller.user_id,
            caller: caller.session_id,
            now: self.0.clock.now(),
            after,
            // One more shows whether there is another page.
            limit: limit.saturating_add(1),
        };
        let found = self.0.reader.live_sessions(&query).await;
        let found = found.map_err(|e| not_stored("read the sessions", e))?;
        let mut found = found.ok_or(SessionError::Unauthenticated)?;
        let has_more = found.len() > usize::from(limit);
        found.truncate(limit.into());
        let last = found.last().filter(|_| has_more);
        let next = last.map(|last| SessionPosition {
            created_at: last.created_at,
            id: last.id,
        });
        let sessions = found
            .into_iter()
            .map(|session| summary(session, caller.session_id));
        Ok(SessionPage {
            sessions: sessions.collect(),
            next,
        })
    }

    fn record(&self, request_id: &str, now: OffsetDateTime) -> SessionRecord {
        SessionRecord {
            id: AuditEntryId::from_uuid(self.0.ids.new_id()),
            request_id: request_id.to_owned(),
            created_at: now,
        }
    }
}

fn summary(session: LiveSession, current: SessionId) -> SessionSummary {
    SessionSummary {
        id: session.id,
        device_label: session.device_label,
        created_at: session.created_at,
        last_used_at: session.last_used_at,
        expires_at: session.expires_at,
        is_current: session.id == current,
    }
}

/// The log says that it happened, but not to whom: that is only in the audit log.
async fn end_for_reuse(mut tx: Box<dyn RefreshUnitOfWork>, record: &SessionRecord) -> SessionError {
    if let Err(reason) = tx.end_for_reuse(record).await {
        roll_back(tx).await;
        error!(%reason, "a session could not be ended although its refresh token was reused");
        return not_stored("end the session after reuse", reason);
    }
    match tx.commit().await {
        Ok(()) => {
            warn!("a refresh token was used twice, so its session was ended");
            SessionError::Unauthenticated
        }
        Err(reason) => {
            error!(%reason, "a session may still be live although its refresh token was reused");
            not_committed(reason)
        }
    }
}

/// If this fails, the adapter ends the transaction in another way.
async fn roll_back(tx: Box<dyn RefreshUnitOfWork>) {
    let _ = tx.rollback().await;
}

const fn not_committed(error: CommitError) -> SessionError {
    match error {
        CommitError::RolledBack => SessionError::Unavailable,
        CommitError::OutcomeUnknown => SessionError::OutcomeUnknown,
    }
}

fn not_stored(step: &'static str, error: RepositoryError) -> SessionError {
    match error {
        RepositoryError::Unavailable => SessionError::Unavailable,
        other => failed(step, other),
    }
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> SessionError {
    error!(step, %reason, "a request about sessions failed");
    SessionError::Failed
}

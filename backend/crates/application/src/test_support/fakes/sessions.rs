use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    EmailAddress, PasswordHash, RefreshState, RefreshTokenHash, SessionEndReason, SessionId,
    SessionPosition, UserId,
};
use time::OffsetDateTime;
use tokio::sync::OwnedMutexGuard;

use super::InMemoryStore;
use super::store::Shared;
use crate::UserProfile;
use crate::ports::{
    CommitError, CredentialReader, Credentials, LiveSession, NewSession, OwnCredentialReader,
    RefreshUnitOfWork, RepositoryError, Rotation, SessionEnding, SessionQuery, SessionReader,
    SessionRecord, SessionStart, SessionStore, SessionStoreError, SessionToEnd, UnitOfWorkError,
};
use crate::test_support::contracts::{StoredSession, StoredToken};

pub(super) const REVOKED: &str = "SESSION_REVOKED";
pub(super) const PASSWORD_RESET: &str = "PASSWORD_RESET";
pub(super) const REUSED: &str = "REFRESH_TOKEN_REUSE_DETECTED";

impl StoredSession {
    pub(super) fn new(user_id: UserId, session: &NewSession) -> Self {
        Self {
            user_id,
            device_label: session.device_label.clone(),
            created_at: session.created_at,
            last_used_at: session.created_at,
            expires_at: session.expires_at,
            end: None,
            tokens: vec![StoredToken {
                id: session.refresh_token_id,
                hash: session.refresh_token_hash,
                issued_at: session.created_at,
                used_at: None,
            }],
            records: Vec::new(),
        }
    }

    pub(super) const fn is_live(&self, now: OffsetDateTime) -> bool {
        self.end.is_none() && now.unix_timestamp_nanos() < self.expires_at.unix_timestamp_nanos()
    }

    fn end(&mut self, reason: SessionEndReason, record: &SessionRecord) {
        self.end = Some((reason, record.created_at));
        let action = match reason {
            SessionEndReason::TokenReuse => REUSED,
            SessionEndReason::Logout | SessionEndReason::UserRevoked => REVOKED,
            SessionEndReason::PasswordReset => PASSWORD_RESET,
        };
        self.records.push((action.to_owned(), record.clone()));
    }

    fn token(&mut self, hash: &RefreshTokenHash) -> Option<&mut StoredToken> {
        self.tokens.iter_mut().find(|token| token.hash == *hash)
    }
}

/// A locked session, changed in a copy until the commit.
#[derive(Debug)]
struct InMemoryRefresh {
    shared: Arc<Shared>,
    id: SessionId,
    token: RefreshTokenHash,
    state: RefreshState,
    data: StoredSession,
    failed: bool,
    _lock: OwnedMutexGuard<()>,
}

impl InMemoryRefresh {
    /// Changes the copy, unless something has failed or the session has ended.
    fn change(
        &mut self,
        change: impl FnOnce(&mut StoredSession, &RefreshTokenHash) -> Result<(), RepositoryError>,
    ) -> Result<(), RepositoryError> {
        if self.failed {
            return Err(RepositoryError::Unavailable);
        }
        self.failed = true;
        self.shared.faults.operation()?;
        if self.data.end.is_some() {
            return Err(RepositoryError::NotWritable);
        }
        change(&mut self.data, &self.token)?;
        self.failed = false;
        Ok(())
    }
}

#[async_trait]
impl RefreshUnitOfWork for InMemoryRefresh {
    fn user_id(&self) -> UserId {
        self.data.user_id
    }

    fn session_id(&self) -> SessionId {
        self.id
    }

    fn state(&self) -> RefreshState {
        self.state
    }

    async fn rotate(&mut self, rotation: &Rotation) -> Result<(), RepositoryError> {
        self.change(|session, hash| {
            let old = session.token(hash).ok_or(RepositoryError::NotFound)?;
            if old.used_at.is_some() {
                return Err(RepositoryError::NotWritable);
            }
            old.used_at = Some(rotation.issued_at);
            session.tokens.push(StoredToken {
                id: rotation.token_id,
                hash: rotation.token_hash,
                issued_at: rotation.issued_at,
                used_at: None,
            });
            session.last_used_at = rotation.last_used_at;
            session.expires_at = rotation.expires_at;
            Ok(())
        })
    }

    async fn end_for_reuse(&mut self, record: &SessionRecord) -> Result<(), RepositoryError> {
        self.change(|session, _| {
            session.end(SessionEndReason::TokenReuse, record);
            Ok(())
        })
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        if self.failed {
            return Err(CommitError::RolledBack);
        }
        let Self { shared, .. } = &*self;
        shared.faults.commit(|| {
            let data = self.data.clone();
            shared.committed().sessions.insert(self.id, data);
        })
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

#[async_trait]
impl SessionStore for InMemoryStore {
    async fn start(
        &self,
        user_id: UserId,
        compared: &PasswordHash,
        session: &NewSession,
    ) -> Result<SessionStart, SessionStoreError> {
        if self.0.faults.begin() {
            return Err(RepositoryError::Unavailable.into());
        }
        self.0.faults.operation()?;
        let _shared = self.0.share_user(user_id).await?;
        {
            let committed = self.0.committed();
            let user = committed.users.get(&user_id);
            if user.is_none_or(|user| user.password_hash != compared.reveal()) {
                return Ok(SessionStart::PasswordChanged);
            }
            let has_token = |s: &StoredSession| {
                let mut hashes = s.tokens.iter().map(|token| token.hash);
                hashes.any(|hash| hash == session.refresh_token_hash)
            };
            if committed.sessions.contains_key(&session.id)
                || committed.sessions.values().any(has_token)
            {
                return Err(RepositoryError::Duplicate.into());
            }
        }
        self.0.faults.commit(|| {
            let data = StoredSession::new(user_id, session);
            self.0.committed().sessions.insert(session.id, data);
        })?;
        Ok(SessionStart::Started)
    }

    async fn end(
        &self,
        user_id: UserId,
        session: SessionToEnd,
        record: &SessionRecord,
    ) -> Result<SessionEnding, SessionStoreError> {
        if self.0.faults.begin() {
            return Err(RepositoryError::Unavailable.into());
        }
        let (caller, target, reason) = match session {
            SessionToEnd::Own(id) => (None, id, SessionEndReason::Logout),
            SessionToEnd::Chosen { caller, target } => {
                (Some(caller), target, SessionEndReason::UserRevoked)
            }
        };
        let mut ids = vec![target];
        ids.extend(caller.filter(|caller| *caller != target));
        ids.sort();
        let mut locks = Vec::new();
        for id in ids {
            locks.push(self.0.lock_session(id).await?);
        }
        self.0.faults.operation()?;
        let own = |id: SessionId| {
            let session = self.0.committed().sessions.get(&id).cloned();
            session.filter(|session| session.user_id == user_id)
        };
        if let Some(caller) = caller
            && !own(caller).is_some_and(|session| session.is_live(record.created_at))
        {
            return Ok(SessionEnding::CallerNotLive);
        }
        let Some(mut data) = own(target) else {
            return Ok(SessionEnding::Unknown);
        };
        if data.end.is_some() {
            return Ok(SessionEnding::HadEnded);
        }
        data.end(reason, record);
        self.0.faults.commit(|| {
            self.0.committed().sessions.insert(target, data);
        })?;
        Ok(SessionEnding::Ended)
    }

    async fn lock_by_token(
        &self,
        token: &RefreshTokenHash,
    ) -> Result<Option<Box<dyn RefreshUnitOfWork>>, RepositoryError> {
        if self.0.faults.begin() {
            return Err(RepositoryError::Unavailable);
        }
        self.0.faults.operation()?;
        let id = {
            let committed = self.0.committed();
            let mut sessions = committed.sessions.iter();
            let found = sessions.find(|(_, s)| s.tokens.iter().any(|t| t.hash == *token));
            found.map(|(id, _)| *id)
        };
        let Some(id) = id else {
            return Ok(None);
        };
        let lock = self.0.lock_session(id).await?;
        // Copied only now: what was committed while waiting must be visible.
        let data = self.0.committed().sessions.get(&id).cloned();
        let Some(mut data) = data else {
            return Ok(None);
        };
        let Some(is_token_used) = data.token(token).map(|token| token.used_at.is_some()) else {
            return Ok(None);
        };
        Ok(Some(Box::new(InMemoryRefresh {
            shared: Arc::clone(&self.0),
            id,
            token: *token,
            state: RefreshState {
                is_token_used,
                has_session_ended: data.end.is_some(),
                last_used_at: data.last_used_at,
                expires_at: data.expires_at,
            },
            data,
            failed: false,
            _lock: lock,
        })))
    }
}

#[async_trait]
impl SessionReader for InMemoryStore {
    async fn live_sessions(
        &self,
        query: &SessionQuery,
    ) -> Result<Option<Vec<LiveSession>>, RepositoryError> {
        self.0.faults.operation()?;
        let committed = self.0.committed();
        let mut live: Vec<_> = committed
            .sessions
            .iter()
            .filter(|(_, session)| session.user_id == query.user_id && session.is_live(query.now))
            .map(|(id, session)| LiveSession {
                id: *id,
                device_label: session.device_label.clone(),
                created_at: session.created_at,
                last_used_at: session.last_used_at,
                expires_at: session.expires_at,
            })
            .collect();
        if live.iter().all(|session| session.id != query.caller) {
            return Ok(None);
        }
        let position = |session: &LiveSession| SessionPosition {
            created_at: session.created_at,
            id: session.id,
        };
        live.retain(|session| query.after.is_none_or(|after| position(session) < after));
        live.sort_by_key(|session| std::cmp::Reverse(position(session)));
        live.truncate(query.limit.into());
        Ok(Some(live))
    }
}

#[async_trait]
impl CredentialReader for InMemoryStore {
    async fn find_credentials(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Credentials>, RepositoryError> {
        self.0.faults.operation()?;
        Ok(credentials(&self.0, |user| {
            user.email.canonical() == email.canonical()
        }))
    }
}

#[async_trait]
impl OwnCredentialReader for InMemoryStore {
    async fn find_own(&self, user_id: UserId) -> Result<Option<Credentials>, RepositoryError> {
        self.0.faults.operation()?;
        Ok(credentials(&self.0, |user| user.id == user_id))
    }
}

fn credentials(shared: &Shared, is_wanted: impl Fn(&UserProfile) -> bool) -> Option<Credentials> {
    let user = shared.profile(is_wanted)?;
    let committed = shared.committed();
    let stored = committed.users.get(&user.id)?;
    Some(Credentials {
        password_hash: PasswordHash::from_stored(stored.password_hash.clone()),
        user,
    })
}

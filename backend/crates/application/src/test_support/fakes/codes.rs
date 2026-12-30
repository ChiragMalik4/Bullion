use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    ActiveCode, CodeHash, CodeHistory, CodePurpose, EMAILS_THAT_COUNT, EmailAddress, PasswordHash,
    SessionEndReason, SessionId, UserId,
};
use tokio::sync::{OwnedMutexGuard, OwnedRwLockWriteGuard};

use super::InMemoryStore;
use super::sessions::PASSWORD_RESET;
use super::store::Shared;
use crate::UserProfile;
use crate::ports::{
    CodeRecord, CodeState, CommitError, NewCode, RepositoryError, ResetStore, ResetUnitOfWork,
    UnitOfWorkError, VerificationStore, VerificationUnitOfWork, WrongCode,
};
use crate::test_support::contracts::{StoredCode, StoredCodes, StoredSession};

const VERIFIED: &str = "EMAIL_VERIFIED";

impl StoredCode {
    pub(super) fn new(purpose: CodePurpose, code: &NewCode) -> Self {
        Self {
            id: code.id,
            purpose,
            hash: *code.hash.as_bytes(),
            created_at: code.created_at,
            ended_at: None,
        }
    }
}

impl StoredCodes {
    fn active(&mut self, purpose: CodePurpose) -> Option<&mut StoredCode> {
        let mut codes = self.codes.iter_mut();
        codes.find(|code| code.purpose == purpose && code.ended_at.is_none())
    }

    /// What a transaction reads, no more than the port promises.
    fn state(&mut self, purpose: CodePurpose) -> CodeState {
        let active = self.active(purpose).map(|code| ActiveCode {
            hash: CodeHash::from_bytes(code.hash),
            issued_at: code.created_at,
        });
        let own = self.wrong.iter().filter(|(of, _)| *of == purpose);
        let mut wrong: Vec<_> = own.map(|(_, wrong)| wrong.attempted_at).collect();
        wrong.sort_by_key(|at| std::cmp::Reverse(*at));
        wrong.truncate(CodeHistory::WRONG_THAT_COUNT);
        let mut emails: Vec<_> = self.codes.iter().map(|code| code.created_at).collect();
        emails.sort_by_key(|at| std::cmp::Reverse(*at));
        emails.truncate(EMAILS_THAT_COUNT);
        CodeState {
            history: CodeHistory::from_stored(active, wrong),
            emails,
        }
    }

    fn end_code(&mut self, purpose: CodePurpose, record: &CodeRecord) -> bool {
        let active = self.active(purpose);
        active
            .map(|code| code.ended_at = Some(record.created_at))
            .is_some()
    }
}

/// A locked user, changed in a copy until the commit.
#[derive(Debug)]
struct InMemoryCodes {
    shared: Arc<Shared>,
    user: UserProfile,
    purpose: CodePurpose,
    state: CodeState,
    data: StoredCodes,
    /// Those that a reset has ended.
    sessions: Vec<(SessionId, StoredSession)>,
    failed: bool,
    _sessions: Vec<OwnedMutexGuard<()>>,
    _user: OwnedRwLockWriteGuard<()>,
}

impl InMemoryStore {
    async fn lock_codes(
        &self,
        purpose: CodePurpose,
        is_wanted: impl Fn(&UserProfile) -> bool,
    ) -> Result<Option<Box<InMemoryCodes>>, RepositoryError> {
        if self.0.faults.begin() {
            return Err(RepositoryError::Unavailable);
        }
        self.0.faults.operation()?;
        let Some(id) = self.0.profile(&is_wanted).map(|user| user.id) else {
            return Ok(None);
        };
        let lock = self.0.lock_user(id).await?;
        // Copied only now: what was committed while waiting must be visible.
        let user = self.0.profile(&is_wanted);
        let data = self.0.committed().users.get(&id).cloned();
        let (Some(user), Some(mut data)) = (user, data) else {
            return Ok(None);
        };
        Ok(Some(Box::new(InMemoryCodes {
            shared: Arc::clone(&self.0),
            user,
            purpose,
            state: data.state(purpose),
            data,
            sessions: Vec::new(),
            failed: false,
            _sessions: Vec::new(),
            _user: lock,
        })))
    }
}

impl InMemoryCodes {
    /// Changes the copy, unless something has failed.
    fn change(
        &mut self,
        change: impl FnOnce(&mut StoredCodes, CodePurpose) -> Result<(), RepositoryError>,
    ) -> Result<(), RepositoryError> {
        if self.failed {
            return Err(RepositoryError::Unavailable);
        }
        self.failed = true;
        self.shared.faults.operation()?;
        change(&mut self.data, self.purpose)?;
        self.failed = false;
        Ok(())
    }

    fn store_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.change(|data, purpose| {
            if let Some(active) = data.active(purpose) {
                active.ended_at = Some(code.created_at);
            }
            data.codes.push(StoredCode::new(purpose, code));
            Ok(())
        })
    }

    fn store_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        self.change(|data, purpose| {
            data.wrong.push((purpose, *attempt));
            Ok(())
        })
    }

    async fn end_sessions(&mut self, record: &CodeRecord) -> Result<(), RepositoryError> {
        let id = self.user.id;
        let mut ids: Vec<_> = {
            let committed = self.shared.committed();
            let own = committed.sessions.iter().filter(|(_, s)| s.user_id == id);
            own.map(|(id, _)| *id).collect()
        };
        ids.sort();
        for id in ids {
            self._sessions.push(self.shared.lock_session(id).await?);
            let session = self.shared.committed().sessions.get(&id).cloned();
            if let Some(mut session) = session.filter(|session| session.end.is_none()) {
                session.end = Some((SessionEndReason::PasswordReset, record.created_at));
                self.sessions.push((id, session));
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<(), CommitError> {
        if self.failed {
            return Err(CommitError::RolledBack);
        }
        self.shared.faults.commit(|| {
            let mut committed = self.shared.committed();
            committed.users.insert(self.user.id, self.data.clone());
            committed.sessions.extend(self.sessions.iter().cloned());
        })
    }
}

#[async_trait]
impl VerificationStore for InMemoryStore {
    async fn lock_for_verification(
        &self,
        user_id: UserId,
    ) -> Result<Option<Box<dyn VerificationUnitOfWork>>, RepositoryError> {
        let locked = self.lock_codes(CodePurpose::VerifyEmail, |user| user.id == user_id);
        Ok(locked.await?.map(|locked| locked as _))
    }
}

#[async_trait]
impl ResetStore for InMemoryStore {
    async fn lock_for_reset(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Box<dyn ResetUnitOfWork>>, RepositoryError> {
        let is_wanted = |user: &UserProfile| user.email.canonical() == email.canonical();
        let locked = self.lock_codes(CodePurpose::ResetPassword, is_wanted);
        Ok(locked.await?.map(|locked| locked as _))
    }
}

#[async_trait]
impl VerificationUnitOfWork for InMemoryCodes {
    fn user(&self) -> &UserProfile {
        &self.user
    }

    fn codes(&self) -> &CodeState {
        &self.state
    }

    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.store_code(code)
    }

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        self.store_wrong(attempt)
    }

    async fn confirm_address(&mut self, record: &CodeRecord) -> Result<(), RepositoryError> {
        self.change(|data, purpose| {
            if data.verified_at.is_some() || !data.end_code(purpose, record) {
                return Err(RepositoryError::NotWritable);
            }
            data.verified_at = Some(record.created_at);
            data.records.push((VERIFIED.to_owned(), record.clone()));
            Ok(())
        })
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.finish()
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

#[async_trait]
impl ResetUnitOfWork for InMemoryCodes {
    fn user_id(&self) -> UserId {
        self.user.id
    }

    fn address(&self) -> &EmailAddress {
        &self.user.email
    }

    fn codes(&self) -> &CodeState {
        &self.state
    }

    async fn replace_code(&mut self, code: &NewCode) -> Result<(), RepositoryError> {
        self.store_code(code)
    }

    async fn count_wrong(&mut self, attempt: &WrongCode) -> Result<(), RepositoryError> {
        self.store_wrong(attempt)
    }

    async fn replace_password(
        &mut self,
        hash: &PasswordHash,
        record: &CodeRecord,
    ) -> Result<(), RepositoryError> {
        self.change(|data, purpose| {
            if !data.end_code(purpose, record) {
                return Err(RepositoryError::NotWritable);
            }
            hash.reveal().clone_into(&mut data.password_hash);
            data.records
                .push((PASSWORD_RESET.to_owned(), record.clone()));
            Ok(())
        })?;
        let ended = self.end_sessions(record).await;
        self.failed = ended.is_err();
        ended
    }

    async fn commit(self: Box<Self>) -> Result<(), CommitError> {
        self.finish()
    }

    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError> {
        Ok(())
    }
}

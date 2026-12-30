//! Notes in one list which ports are used, so that a test sees their order, and that nothing
//! happens twice.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use domain::{EmailAddress, Password, PasswordHash, RefreshTokenHash, UserId};

use crate::ports::{
    CredentialReader, Credentials, NewSession, PasswordCheck, PasswordHasher, PasswordHasherError,
    Pause, RefreshUnitOfWork, RepositoryError, SessionEnding, SessionRecord, SessionStart,
    SessionStore, SessionStoreError, SessionToEnd,
};
use crate::test_support::fakes::{InMemoryStore, RecordingPause};

pub(super) struct Recorder {
    pub store: InMemoryStore,
    pub passwords: Arc<dyn PasswordHasher>,
    pub pause: RecordingPause,
    /// The next comparison fails with this.
    pub hasher_fails: Mutex<Option<PasswordHasherError>>,
    /// The password is replaced by this just before the next session starts.
    pub resets_password: Mutex<Option<String>>,
    events: Mutex<Vec<&'static str>>,
}

impl Recorder {
    pub fn new(
        store: InMemoryStore,
        passwords: Arc<dyn PasswordHasher>,
        pause: RecordingPause,
    ) -> Self {
        Self {
            store,
            passwords,
            pause,
            hasher_fails: Mutex::default(),
            resets_password: Mutex::default(),
            events: Mutex::default(),
        }
    }

    fn note(&self, event: &'static str) {
        self.events.lock().unwrap().push(event);
    }

    /// Everything since the last call.
    pub fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

#[async_trait]
impl CredentialReader for Recorder {
    async fn find_credentials(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Credentials>, RepositoryError> {
        self.note("read the user");
        self.store.find_credentials(email).await
    }
}

#[async_trait]
impl PasswordHasher for Recorder {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        self.passwords.hash(password).await
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        self.note("compare");
        let planned = self.hasher_fails.lock().unwrap().take();
        match planned {
            Some(error) => Err(error),
            None => self.passwords.verify(password, stored).await,
        }
    }
}

#[async_trait]
impl Pause for Recorder {
    async fn wait(&self, time: Duration) {
        self.note("wait");
        self.pause.wait(time).await;
    }
}

#[async_trait]
impl SessionStore for Recorder {
    async fn start(
        &self,
        user_id: UserId,
        compared: &PasswordHash,
        session: &NewSession,
    ) -> Result<SessionStart, SessionStoreError> {
        self.note("start");
        let reset = self.resets_password.lock().unwrap().take();
        if let Some(hash) = reset {
            self.store.set_password_hash(user_id, &hash);
        }
        self.store.start(user_id, compared, session).await
    }

    async fn end(
        &self,
        user_id: UserId,
        session: SessionToEnd,
        record: &SessionRecord,
    ) -> Result<SessionEnding, SessionStoreError> {
        self.note("end");
        self.store.end(user_id, session, record).await
    }

    async fn lock_by_token(
        &self,
        token: &RefreshTokenHash,
    ) -> Result<Option<Box<dyn RefreshUnitOfWork>>, RepositoryError> {
        self.note("lock");
        self.store.lock_by_token(token).await
    }
}

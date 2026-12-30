//! What the tests of verification and reset have in common.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    CodeHash, CodePurpose, CodeSubject, EmailAddress, EmailCode, Password, PasswordHash, UserId,
};

use super::{Fixture, settle};
use crate::ports::{
    AccessTokens as _, CodeHasher, PasswordCheck, PasswordHasher, PasswordHasherError,
    RepositoryError, ResetStore, ResetUnitOfWork, VerificationStore, VerificationUnitOfWork,
};
use crate::test_support::contracts::StoredCodes;
use crate::test_support::fakes::{FakeCodeHasher, InMemoryStore, ManualClock};
use crate::test_support::samples::at;
use crate::{
    Caller, ClientNetwork, CodePorts, EmailVerificationService, PasswordResetService, RateLimiter,
    Registered, ResetError, ResetPorts, ResetRequest, VerificationPorts,
};

pub(super) const ASHA: &str = "asha@example.com";
pub(super) const NEW: &str = "another long secret";

/// Everything that a request may do before it is answered.
pub(super) struct Watched {
    store: InMemoryStore,
    passwords: Arc<dyn PasswordHasher>,
    pub locks: AtomicUsize,
    /// For each comparison, whether there was something to compare with.
    pub compared: Mutex<Vec<bool>>,
    pub hashed: AtomicUsize,
    pub is_busy: Mutex<Option<PasswordHasherError>>,
}

impl Watched {
    fn count_lock(&self) {
        self.locks.fetch_add(1, Ordering::Relaxed);
    }

    /// Locks, hashes and comparisons since the last call.
    pub fn take(&self) -> (usize, usize, Vec<bool>) {
        (
            self.locks.swap(0, Ordering::Relaxed),
            self.hashed.swap(0, Ordering::Relaxed),
            std::mem::take(&mut *self.compared.lock().unwrap()),
        )
    }
}

#[async_trait]
impl VerificationStore for Watched {
    async fn lock_for_verification(
        &self,
        user_id: UserId,
    ) -> Result<Option<Box<dyn VerificationUnitOfWork>>, RepositoryError> {
        self.count_lock();
        self.store.lock_for_verification(user_id).await
    }
}

#[async_trait]
impl ResetStore for Watched {
    async fn lock_for_reset(
        &self,
        email: &EmailAddress,
    ) -> Result<Option<Box<dyn ResetUnitOfWork>>, RepositoryError> {
        self.count_lock();
        self.store.lock_for_reset(email).await
    }
}

impl CodeHasher for Watched {
    fn hash(&self, subject: CodeSubject, code: &EmailCode) -> CodeHash {
        FakeCodeHasher.hash(subject, code)
    }

    fn matches(&self, subject: CodeSubject, code: &EmailCode, stored: Option<&CodeHash>) -> bool {
        self.compared.lock().unwrap().push(stored.is_some());
        FakeCodeHasher.matches(subject, code, stored)
    }
}

#[async_trait]
impl PasswordHasher for Watched {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        self.hashed.fetch_add(1, Ordering::Relaxed);
        let planned = self.is_busy.lock().unwrap().take();
        match planned {
            Some(error) => Err(error),
            None => self.passwords.hash(password).await,
        }
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        self.passwords.verify(password, stored).await
    }
}

/// Asha, registered at second 0 with a first code, and both services.
pub(super) struct Setup {
    pub f: Fixture,
    pub watched: Arc<Watched>,
    pub limiter: Arc<RateLimiter>,
    time: Arc<ManualClock>,
    pub verification: EmailVerificationService,
    pub resets: PasswordResetService,
    pub first: Registered,
    pub caller: Caller,
    /// The code of the registration.
    pub first_code: String,
}

impl Setup {
    pub async fn new() -> Self {
        let time = Arc::new(ManualClock::default());
        Self::with(Arc::new(RateLimiter::new(time.clone())), time, true).await
    }

    pub async fn without_sender() -> Self {
        let time = Arc::new(ManualClock::default());
        Self::with(Arc::new(RateLimiter::new(time.clone())), time, false).await
    }

    /// With tables for resets that are too small for more than this many pairs.
    pub async fn with_capacity(resets: usize) -> Self {
        let time = Arc::new(ManualClock::default());
        let limiter = RateLimiter::with_capacity(time.clone(), 1_000, 1_000, resets);
        Self::with(Arc::new(limiter), time, true).await
    }

    async fn with(limiter: Arc<RateLimiter>, time: Arc<ManualClock>, has_sender: bool) -> Self {
        let f = Fixture::new();
        let first = f.register(ASHA).await.unwrap();
        settle().await;
        let first_code = f.emails.take().pop().unwrap().code.reveal().to_owned();
        f.steered.take_reached();
        let watched = Arc::new(Watched {
            store: f.store.clone(),
            passwords: f.passwords.clone(),
            locks: AtomicUsize::default(),
            compared: Mutex::default(),
            hashed: AtomicUsize::default(),
            is_busy: Mutex::default(),
        });
        let mut codes = CodePorts {
            hasher: watched.clone(),
            ..f.codes.clone()
        };
        if !has_sender {
            codes.sender = None;
        }
        let verification = EmailVerificationService::new(VerificationPorts {
            store: watched.clone(),
            codes: codes.clone(),
            clock: f.clock.clone(),
        });
        let ports = ResetPorts {
            store: watched.clone(),
            passwords: watched.clone(),
            codes,
            clock: f.clock.clone(),
        };
        let claims = f.tokens.verify(first.tokens.access_token.reveal()).unwrap();
        Self {
            watched,
            time,
            verification,
            resets: PasswordResetService::new(limiter.clone(), ports),
            limiter,
            caller: Caller {
                user_id: claims.user_id,
                session_id: claims.session_id,
            },
            first,
            first_code,
            f,
        }
    }

    /// Moves both clocks to this second.
    pub fn at(&self, second: i64) {
        self.f.clock.set(at(second));
        self.time.set(Duration::from_secs(second.unsigned_abs()));
    }

    pub fn stored(&self) -> StoredCodes {
        self.f.store.codes(self.first.user.id).unwrap()
    }

    /// The codes of this purpose, and how many of them still work.
    pub fn count(&self, purpose: CodePurpose) -> (usize, usize) {
        let codes = self.stored().codes.into_iter();
        let codes: Vec<_> = codes.filter(|code| code.purpose == purpose).collect();
        let active = codes.iter().filter(|code| code.ended_at.is_none());
        (codes.len(), active.count())
    }

    pub fn wrong(&self, purpose: CodePurpose) -> usize {
        let wrong = self.stored().wrong;
        wrong.iter().filter(|(of, _)| *of == purpose).count()
    }

    /// The code of the only email since the last call, or `None` if there was none.
    pub fn emailed(&self) -> Option<String> {
        let mut emails = self.f.emails.take();
        assert!(emails.len() <= 1, "more than one email");
        let email = emails.pop()?;
        assert_eq!(email.to.original(), ASHA);
        Some(email.code.reveal().to_owned())
    }

    /// Asks for a code and returns it, once the background is done.
    pub async fn forgot(&self, client: u8) -> Option<String> {
        self.resets
            .forgot(Some(ASHA), from(client), "req_forgot")
            .unwrap();
        settle().await;
        self.emailed()
    }

    pub async fn reset(&self, client: u8, code: &str) -> Result<(), ResetError> {
        let request = reset_request(ASHA, code);
        self.resets.reset(request, from(client), "req_reset").await
    }
}

pub(super) fn from(client: u8) -> ClientNetwork {
    ClientNetwork::of([192, 0, 2, client].into())
}

pub(super) fn reset_request(email: &str, code: &str) -> ResetRequest {
    ResetRequest {
        email: Some(email.to_owned()),
        code: Some(code.to_owned()),
        new_password: Some(NEW.to_owned()),
    }
}

/// Another code of six digits.
pub(super) fn not(code: &str) -> &'static str {
    if code == "999999" { "888888" } else { "999999" }
}

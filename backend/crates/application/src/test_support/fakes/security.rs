//! Fast and predictable stand-ins. They protect nothing.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    AccessClaims, AccessToken, CodeHash, CodeSubject, EmailCode, Password, PasswordHash,
    RefreshToken, RefreshTokenHash,
};

use crate::ports::{
    AccessTokenError, AccessTokens, Clock, CodeEmail, CodeHasher, EmailSender, EmailSenderError,
    MonotonicClock, PasswordCheck, PasswordHasher, PasswordHasherError, Pause, SecretError,
    SecretGenerator,
};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A [`MonotonicClock`] that moves only when a test moves it.
#[derive(Debug, Default)]
pub struct ManualClock(Mutex<Duration>);

impl ManualClock {
    pub fn set(&self, elapsed: Duration) {
        *lock(&self.0) = elapsed;
    }

    pub fn advance(&self, by: Duration) {
        *lock(&self.0) += by;
    }
}

impl MonotonicClock for ManualClock {
    fn elapsed(&self) -> Duration {
        *lock(&self.0)
    }
}

/// Remembers every wait. Each lasts until the test ends all of them, or not at all.
#[derive(Debug)]
pub struct RecordingPause {
    waits: Mutex<Vec<Duration>>,
    gate: tokio::sync::Semaphore,
}

impl RecordingPause {
    /// Waits for no time.
    pub fn open() -> Self {
        Self::with(tokio::sync::Semaphore::MAX_PERMITS)
    }

    /// Waits until [`end_all`](Self::end_all).
    pub fn closed() -> Self {
        Self::with(0)
    }

    fn with(permits: usize) -> Self {
        Self {
            waits: Mutex::default(),
            gate: tokio::sync::Semaphore::new(permits),
        }
    }

    pub fn waits(&self) -> Vec<Duration> {
        lock(&self.waits).clone()
    }

    pub fn end_all(&self) {
        self.gate.close();
    }
}

#[async_trait]
impl Pause for RecordingPause {
    async fn wait(&self, time: Duration) {
        lock(&self.waits).push(time);
        let _over = self.gate.acquire().await;
    }
}

/// Remembers the passwords behind its hashes.
#[derive(Debug, Default)]
pub struct FakePasswordHasher(Mutex<HashMap<String, Password>>);

#[async_trait]
impl PasswordHasher for FakePasswordHasher {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError> {
        let mut hashes = lock(&self.0);
        let hash = format!("fake-hash-{}", hashes.len());
        hashes.insert(hash.clone(), password);
        Ok(PasswordHash::from_stored(hash))
    }

    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        let Some(stored) = stored else {
            return Ok(PasswordCheck::Wrong);
        };
        let hashes = lock(&self.0);
        let expected = hashes
            .get(stored.reveal())
            .ok_or(PasswordHasherError::Failed)?;
        Ok(if expected.reveal() == password.reveal() {
            PasswordCheck::Correct { is_outdated: false }
        } else {
            PasswordCheck::Wrong
        })
    }
}

/// Knows its tokens by heart.
pub struct FakeAccessTokens {
    clock: Arc<dyn Clock>,
    issued: Mutex<HashMap<String, AccessClaims>>,
}

impl FakeAccessTokens {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            issued: Mutex::default(),
        }
    }
}

impl AccessTokens for FakeAccessTokens {
    fn issue(&self, claims: &AccessClaims) -> AccessToken {
        let token = format!("fake-token-{}", claims.token_id);
        lock(&self.issued).insert(token.clone(), *claims);
        AccessToken::from_signed(token)
    }

    fn verify(&self, token: &str) -> Result<AccessClaims, AccessTokenError> {
        let claims = lock(&self.issued).get(token).copied();
        let claims = claims.ok_or(AccessTokenError::Invalid)?;
        let now = self.clock.now();
        if claims.is_expired(now) {
            return Err(AccessTokenError::Expired);
        }
        if claims.is_premature(now) {
            return Err(AccessTokenError::Invalid);
        }
        Ok(claims)
    }
}

/// The same secrets in the same order in every run.
#[derive(Debug, Default)]
pub struct SequentialSecrets {
    tokens: AtomicU64,
    codes: AtomicU32,
}

impl SecretGenerator for SequentialSecrets {
    fn refresh_token(&self) -> Result<RefreshToken, SecretError> {
        let count = self.tokens.fetch_add(1, Ordering::Relaxed);
        RefreshToken::parse(&format!("{count:043}")).map_err(|_| SecretError)
    }

    fn refresh_token_hash(&self, token: &RefreshToken) -> RefreshTokenHash {
        let mut hash = [0; 32];
        hash.copy_from_slice(&token.reveal().as_bytes()[11..]);
        RefreshTokenHash::from_bytes(hash)
    }

    fn email_code(&self) -> Result<EmailCode, SecretError> {
        let count = self.codes.fetch_add(1, Ordering::Relaxed);
        EmailCode::from_random(count).ok_or(SecretError)
    }
}

/// Writes user, purpose and code next to each other.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeCodeHasher;

impl CodeHasher for FakeCodeHasher {
    fn hash(&self, subject: CodeSubject, code: &EmailCode) -> CodeHash {
        let mut hash = [0; 32];
        hash[..16].copy_from_slice(subject.user_id.as_uuid().as_bytes());
        hash[16] = subject.purpose as u8;
        hash[17..23].copy_from_slice(code.reveal().as_bytes());
        CodeHash::from_bytes(hash)
    }

    fn matches(&self, subject: CodeSubject, code: &EmailCode, stored: Option<&CodeHash>) -> bool {
        stored.is_some_and(|stored| stored.as_bytes() == self.hash(subject, code).as_bytes())
    }
}

/// Keeps every email for the test, or refuses all of them and counts how often.
#[derive(Debug, Default)]
pub struct RecordingEmails {
    sent: Mutex<Vec<CodeEmail>>,
    is_broken: AtomicBool,
    refused: AtomicUsize,
}

impl RecordingEmails {
    /// Whether it refuses from now on.
    pub fn set_broken(&self, is_broken: bool) {
        self.is_broken.store(is_broken, Ordering::Relaxed);
    }

    /// How many attempts were refused since the last call.
    pub fn take_refused(&self) -> usize {
        self.refused.swap(0, Ordering::Relaxed)
    }

    /// Everything since the last call.
    pub fn take(&self) -> Vec<CodeEmail> {
        std::mem::take(&mut *lock(&self.sent))
    }

    pub fn sent(&self) -> Vec<CodeEmail> {
        lock(&self.sent).clone()
    }
}

#[async_trait]
impl EmailSender for RecordingEmails {
    async fn send_code(&self, email: &CodeEmail) -> Result<(), EmailSenderError> {
        if self.is_broken.load(Ordering::Relaxed) {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(EmailSenderError);
        }
        lock(&self.sent).push(email.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use time::OffsetDateTime;

    use super::*;
    use crate::test_support::contracts::{self, SecurityPorts};
    use crate::test_support::fakes::FixedClock;

    fn ports() -> SecurityPorts {
        let clock = Arc::new(FixedClock::new(
            OffsetDateTime::UNIX_EPOCH + time::Duration::days(20_000),
        ));
        SecurityPorts {
            passwords: Arc::new(FakePasswordHasher::default()),
            tokens: Arc::new(FakeAccessTokens::new(clock.clone())),
            secrets: Arc::new(SequentialSecrets::default()),
            codes: Arc::new(FakeCodeHasher),
            clock,
        }
    }

    macro_rules! run {
        ($suite:ident :: $case:ident) => {
            #[tokio::test]
            async fn $case() {
                contracts::in_time(contracts::$suite::$case(&ports())).await;
            }
        };
    }
    crate::security_contract!(run);

    #[tokio::test]
    async fn emails_are_recorded_without_showing_them() {
        let email = CodeEmail {
            to: domain::EmailAddress::parse("asha@example.com").unwrap(),
            purpose: domain::CodePurpose::VerifyEmail,
            code: EmailCode::parse("004711").unwrap(),
        };
        let emails = RecordingEmails::default();
        emails.send_code(&email).await.unwrap();
        assert_eq!(emails.sent()[0].code.reveal(), "004711");
        let shown = format!("{emails:?}");
        assert!(!shown.contains("4711") && !shown.contains("asha"));
        let broken = RecordingEmails {
            is_broken: true.into(),
            ..Default::default()
        };
        assert_eq!(broken.send_code(&email).await, Err(EmailSenderError));
    }
}

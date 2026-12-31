//! The check of an entered password, shared by everything that asks for one (ADR-0010).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use domain::policy::LOGINS_WAITING;
use domain::{EmailAddress, Password};

use crate::ports::{
    Credentials, PasswordCheck, PasswordHasher, PasswordHasherError, Pause, RepositoryError,
};
use crate::{ClientNetwork, RateLimiter, TooMany};

/// Counts, delays and compares. Login and deletion use the same one, so a guess at one of them
/// also counts for the other.
pub(super) struct PasswordAttempts {
    /// The same limiter as for all other requests.
    limiter: Arc<RateLimiter>,
    waiting: Waiting,
    passwords: Arc<dyn PasswordHasher>,
    pause: Arc<dyn Pause>,
}

/// Why a password was not accepted.
pub(super) enum NotPassed {
    TooMany(TooMany),
    /// The password is wrong or there is no such user. Only this stays a failure.
    Wrong,
    /// The user could not be read, so nothing was compared.
    Read(RepositoryError),
    Compare(PasswordHasherError),
}

/// How many attempts wait for their delay.
#[derive(Default)]
struct Waiting(AtomicUsize);

/// The place of one waiting attempt, free again however its request ends.
struct Place<'a>(&'a AtomicUsize);

impl Waiting {
    fn enter(&self) -> Option<Place<'_>> {
        let next = |waiting| (waiting < LOGINS_WAITING).then_some(waiting + 1);
        let entered = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, next);
        entered.ok().map(|_| Place(&self.0))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl PasswordAttempts {
    pub fn new(
        limiter: Arc<RateLimiter>,
        passwords: Arc<dyn PasswordHasher>,
        pause: Arc<dyn Pause>,
    ) -> Self {
        Self {
            limiter,
            waiting: Waiting::default(),
            passwords,
            pause,
        }
    }

    /// The user whose password was right, with the hash that it was compared with. `find` runs
    /// only after the delay.
    ///
    /// The attempt counts as failed from its start, also if the request is cancelled, and is
    /// forgiven unless a password was compared and is wrong.
    pub async fn check(
        &self,
        client: ClientNetwork,
        email: &EmailAddress,
        password: Password,
        find: impl Future<Output = Result<Option<Credentials>, RepositoryError>> + Send,
    ) -> Result<Credentials, NotPassed> {
        let attempt = self.limiter.begin_login(client, email);
        let attempt = attempt.map_err(NotPassed::TooMany)?;
        self.delay(attempt.delay).await;
        let compared = self.compare(password, find).await;
        if !matches!(compared, Err(NotPassed::Wrong)) {
            self.limiter.forgive(attempt);
        }
        compared
    }

    /// Holds nothing but a place meanwhile. Without a free place, only the delay is skipped.
    async fn delay(&self, delay: Duration) {
        if delay.is_zero() {
            return;
        }
        if let Some(_place) = self.waiting.enter() {
            self.pause.wait(delay).await;
        }
    }

    /// Without a user, the hasher does the same work.
    async fn compare(
        &self,
        password: Password,
        find: impl Future<Output = Result<Option<Credentials>, RepositoryError>> + Send,
    ) -> Result<Credentials, NotPassed> {
        let found = find.await.map_err(NotPassed::Read)?;
        let hash = found.as_ref().map(|found| found.password_hash.clone());
        let checked = self.passwords.verify(password, hash).await;
        match (checked.map_err(NotPassed::Compare)?, found) {
            // An outdated hash stays as it is until the costs change for the first time (M6-3).
            (PasswordCheck::Correct { .. }, Some(found)) => Ok(found),
            _ => Err(NotPassed::Wrong),
        }
    }
}

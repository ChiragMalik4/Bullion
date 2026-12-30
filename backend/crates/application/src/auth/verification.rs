use std::sync::Arc;
use std::time::Duration;

use domain::{CodeDecision, CodePurpose, CodeSubject, next_email_allowed_at};
use time::OffsetDateTime;
use tracing::error;

use super::codes::{CannotSend, CodePorts};
use super::fields::Wrong;
use super::{Caller, FieldError, UserProfile};
use crate::TooMany;
use crate::ports::{
    Clock, CommitError, RepositoryError, VerificationStore, VerificationUnitOfWork, WrongCode,
};

/// Why an address was not verified, or no code was sent. Only after `OutcomeUnknown` something
/// may have been stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationError {
    Invalid(Vec<FieldError>),
    /// Never says why. If the code was compared, the attempt has been stored.
    WrongCode,
    /// The token is genuine, but its user no longer exists.
    UnknownUser,
    AlreadyVerified,
    /// Another code can be sent later.
    TooSoon(TooMany),
    /// This server cannot send emails.
    NoSender,
    /// Nothing was changed. Trying again may help.
    Unavailable,
    /// No email was sent, but the code before may be void. The server repeats nothing.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

pub struct VerificationPorts {
    pub store: Arc<dyn VerificationStore>,
    pub codes: CodePorts,
    pub clock: Arc<dyn Clock>,
}

/// Verifies that an address belongs to its user. It never asks whether the session of the
/// caller is still live (M6-10).
#[derive(Clone)]
pub struct EmailVerificationService(Arc<VerificationPorts>);

type Locked = Box<dyn VerificationUnitOfWork>;

impl EmailVerificationService {
    pub fn new(ports: VerificationPorts) -> Self {
        Self(Arc::new(ports))
    }

    /// Whoever is verified already gets the same answer whatever the code is, so this can be
    /// repeated after an unknown outcome.
    pub async fn verify(
        &self,
        caller: Caller,
        code: Option<&str>,
        request_id: &str,
    ) -> Result<UserProfile, VerificationError> {
        let mut wrong = Wrong::default();
        let Some(code) = wrong.code(code) else {
            return Err(VerificationError::Invalid(wrong.0));
        };
        let mut tx = self.lock(caller).await?;
        let mut user = tx.user().clone();
        if user.is_email_verified {
            roll_back(tx).await;
            return Ok(user);
        }
        // Only now: waiting for the lock takes time.
        let now = self.0.clock.now();
        let subject = CodeSubject {
            user_id: user.id,
            purpose: CodePurpose::VerifyEmail,
        };
        match self
            .0
            .codes
            .decide(subject, &code, &tx.codes().history, now)
        {
            CodeDecision::Refuse => {
                roll_back(tx).await;
                Err(VerificationError::WrongCode)
            }
            CodeDecision::CountAsWrong => {
                let attempt = self.0.codes.wrong(now);
                self.count_wrong(tx, &attempt).await
            }
            CodeDecision::Accept => {
                let record = self.0.codes.record(request_id, now);
                if let Err(error) = tx.confirm_address(&record).await {
                    roll_back(tx).await;
                    return Err(not_stored("verify the address", error));
                }
                tx.commit().await.map_err(not_committed)?;
                user.is_email_verified = true;
                Ok(user)
            }
        }
    }

    /// Nobody learns that a code is wrong before the attempt counts.
    async fn count_wrong(
        &self,
        mut tx: Locked,
        attempt: &WrongCode,
    ) -> Result<UserProfile, VerificationError> {
        if let Err(error) = tx.count_wrong(attempt).await {
            roll_back(tx).await;
            return Err(not_stored("count a wrong code", error));
        }
        tx.commit().await.map_err(not_committed)?;
        Err(VerificationError::WrongCode)
    }

    /// Sends another code, which replaces the one before. Returns when the next one may be
    /// requested. The email may still get lost.
    pub async fn resend(
        &self,
        caller: Caller,
        request_id: &str,
    ) -> Result<OffsetDateTime, VerificationError> {
        let codes = &self.0.codes;
        // Before the database is asked, so that it is the same for everybody (M6-8).
        let reserved = codes.reserve(request_id).map_err(|error| match error {
            CannotSend::NoSender => VerificationError::NoSender,
            CannotSend::Busy => VerificationError::Unavailable,
        })?;
        let mut tx = self.lock(caller).await?;
        if tx.user().is_email_verified {
            roll_back(tx).await;
            return Err(VerificationError::AlreadyVerified);
        }
        let now = self.0.clock.now();
        let mut emails = tx.codes().emails.clone();
        if let Some(allowed_at) = next_email_allowed_at(&emails, now) {
            roll_back(tx).await;
            return Err(VerificationError::TooSoon(TooMany {
                retry_after: until(allowed_at, now),
            }));
        }
        let (user_id, to) = (tx.user().id, tx.user().email.clone());
        let prepared = match codes.prepare(user_id, to, CodePurpose::VerifyEmail, now) {
            Ok(prepared) => prepared,
            Err(error) => {
                roll_back(tx).await;
                return Err(failed("make a code", error));
            }
        };
        if let Err(error) = tx.replace_code(&prepared.code).await {
            roll_back(tx).await;
            return Err(not_stored("store a code", error));
        }
        let committed = reserved.deliver(tx.commit(), prepared).await;
        committed.map_err(not_committed)?;
        emails.push(now);
        Ok(next_email_allowed_at(&emails, now).unwrap_or(now))
    }

    async fn lock(&self, caller: Caller) -> Result<Locked, VerificationError> {
        let locked = self.0.store.lock_for_verification(caller.user_id).await;
        let locked = locked.map_err(|e| not_stored("lock the user", e))?;
        locked.ok_or(VerificationError::UnknownUser)
    }
}

fn until(later: OffsetDateTime, now: OffsetDateTime) -> Duration {
    Duration::try_from(later - now).unwrap_or_default()
}

/// If this fails, the adapter ends the transaction in another way.
async fn roll_back(tx: Locked) {
    let _ = tx.rollback().await;
}

const fn not_committed(error: CommitError) -> VerificationError {
    match error {
        CommitError::RolledBack => VerificationError::Unavailable,
        CommitError::OutcomeUnknown => VerificationError::OutcomeUnknown,
    }
}

fn not_stored(step: &'static str, error: RepositoryError) -> VerificationError {
    match error {
        RepositoryError::Unavailable => VerificationError::Unavailable,
        other => failed(step, other),
    }
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> VerificationError {
    error!(step, %reason, "a verification failed");
    VerificationError::Failed
}

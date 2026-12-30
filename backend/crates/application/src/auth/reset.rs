use std::sync::Arc;

use domain::{
    CodeDecision, CodeHistory, CodePurpose, CodeSubject, EmailAddress, EmailCode, Password,
    PasswordHash, UserId, next_email_allowed_at,
};
use tracing::{error, warn};
use uuid::Uuid;

use super::codes::{CannotSend, CodePorts, delivery};
use super::fields::Wrong;
use super::{FieldError, RequestField};
use crate::ports::{
    Clock, CodeRecord, CommitError, Delivery, EmailSender, PasswordHasher, PasswordHasherError,
    RepositoryError, ResetStore, ResetUnitOfWork,
};
use crate::{ClientNetwork, RateLimiter, ResetEvent};

/// What somebody without a session sent. A missing field is `None`. Contains a password and a
/// code, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct ResetRequest {
    pub email: Option<String>,
    pub code: Option<String>,
    pub new_password: Option<String>,
}

/// Why no password was replaced, or no code was requested. Only after `OutcomeUnknown`
/// something may have been stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetError {
    Invalid(Vec<FieldError>),
    /// Never says why, nor whether the address is known. If the code was compared, the attempt
    /// has been stored.
    WrongCode,
    /// This server cannot send emails.
    NoSender,
    /// Nothing was changed. Trying again may help.
    Unavailable,
    /// The server repeats nothing. The user can find out by signing in with the new password.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

pub struct ResetPorts {
    pub store: Arc<dyn ResetStore>,
    pub passwords: Arc<dyn PasswordHasher>,
    pub codes: CodePorts,
    pub clock: Arc<dyn Clock>,
}

/// Replaces a forgotten password. Anybody can ask, for any address, so no answer reveals
/// whether an address is known, and the work for one that is not is the same as far as
/// possible.
#[derive(Clone)]
pub struct PasswordResetService(Arc<Inner>);

struct Inner {
    limiter: Arc<RateLimiter>,
    ports: ResetPorts,
}

/// A request whose fields are all right.
struct Valid {
    email: EmailAddress,
    code: EmailCode,
    password: Password,
}

type Locked = Box<dyn ResetUnitOfWork>;

impl PasswordResetService {
    pub fn new(limiter: Arc<RateLimiter>, ports: ResetPorts) -> Self {
        Self(Arc::new(Inner { limiter, ports }))
    }

    /// Accepts the wish for a code. The address is looked up only afterwards, in the
    /// background, so the answer cannot depend on it (M6-7). Whatever happens there is only in
    /// the log.
    pub fn forgot(
        &self,
        email: Option<&str>,
        client: ClientNetwork,
        request_id: &str,
    ) -> Result<(), ResetError> {
        let mut wrong = Wrong::default();
        let Some(email) = wrong.email(email) else {
            return Err(ResetError::Invalid(wrong.0));
        };
        let reserved = self.0.ports.codes.reserve(request_id);
        let reserved = reserved.map_err(|error| match error {
            CannotSend::NoSender => ResetError::NoSender,
            CannotSend::Busy => ResetError::Unavailable,
        })?;
        let (inner, sender) = (self.0.clone(), reserved.sender);
        let prepare = async move { inner.prepare_email(sender, &email, client).await };
        reserved.place.prepare_and_deliver(Box::pin(prepare));
        Ok(())
    }

    pub async fn reset(
        &self,
        request: ResetRequest,
        client: ClientNetwork,
        request_id: &str,
    ) -> Result<(), ResetError> {
        let Inner { limiter, ports } = &*self.0;
        let Valid {
            email,
            code,
            password,
        } = check(request).map_err(ResetError::Invalid)?;
        // Before the transaction, so that no user is locked meanwhile, and also for an unknown
        // address. If it cannot be done now, no code is used up.
        let hash = ports.passwords.hash(password).await.map_err(|e| match e {
            PasswordHasherError::Busy => ResetError::Unavailable,
            PasswordHasherError::Failed => failed("hash the password", e),
        })?;
        let locked = ports.store.lock_for_reset(&email).await;
        let locked = locked.map_err(|e| not_stored("lock the user", e))?;
        // Only now: waiting for the lock takes time.
        let now = ports.clock.now();
        let nothing = CodeHistory::default();
        let Some(mut tx) = locked else {
            // The same comparison, for nothing.
            let nobody = subject(UserId::from_uuid(Uuid::nil()));
            ports.codes.decide(nobody, &code, &nothing, now);
            return Err(ResetError::WrongCode);
        };
        let user_id = tx.user_id();
        // Beyond the limit of the network, not even the right code is compared.
        let is_allowed = limiter.allows_reset(client, user_id, ResetEvent::WrongCode);
        let history = if is_allowed {
            &tx.codes().history
        } else {
            &nothing
        };
        match ports.codes.decide(subject(user_id), &code, history, now) {
            CodeDecision::Refuse => {
                roll_back(tx).await;
                Err(ResetError::WrongCode)
            }
            CodeDecision::CountAsWrong => {
                let counted = limiter.count_reset(client, user_id, ResetEvent::WrongCode);
                if let Err(error) = tx.count_wrong(&ports.codes.wrong(now)).await {
                    roll_back(tx).await;
                    return Err(not_stored("count a wrong code", error));
                }
                // Nobody learns that a code is wrong before the attempt counts.
                counted.commit(tx.commit()).await.map_err(not_committed)?;
                Err(ResetError::WrongCode)
            }
            CodeDecision::Accept => {
                let record = ports.codes.record(request_id, now);
                replace(tx, &hash, &record).await
            }
        }
    }
}

impl Inner {
    /// Everything of `forgot` that needs the database. `None` if no email will be sent.
    async fn prepare_email(
        &self,
        sender: Arc<dyn EmailSender>,
        email: &EmailAddress,
        client: ClientNetwork,
    ) -> Option<Delivery> {
        let (limiter, ports) = (&self.limiter, &self.ports);
        let locked = ports.store.lock_for_reset(email).await;
        let mut tx = locked
            .map_err(|e| not_prepared("lock the user", e))
            .ok()??;
        let (now, user_id) = (ports.clock.now(), tx.user_id());
        if next_email_allowed_at(&tx.codes().emails, now).is_some()
            || !limiter.allows_reset(client, user_id, ResetEvent::Email)
        {
            roll_back(tx).await;
            return None;
        }
        let to = tx.address().clone();
        let purpose = CodePurpose::ResetPassword;
        let prepared = match ports.codes.prepare(user_id, to, purpose, now) {
            Ok(prepared) => prepared,
            Err(error) => {
                roll_back(tx).await;
                not_prepared("make a code", error);
                return None;
            }
        };
        let counted = limiter.count_reset(client, user_id, ResetEvent::Email);
        if let Err(error) = tx.replace_code(&prepared.code).await {
            roll_back(tx).await;
            not_prepared("store a code", error);
            return None;
        }
        let commit = counted.commit(tx.commit());
        Some(delivery(sender, Box::pin(commit), prepared))
    }
}

const fn subject(user_id: UserId) -> CodeSubject {
    CodeSubject {
        user_id,
        purpose: CodePurpose::ResetPassword,
    }
}

async fn replace(
    mut tx: Locked,
    hash: &PasswordHash,
    record: &CodeRecord,
) -> Result<(), ResetError> {
    if let Err(error) = tx.replace_password(hash, record).await {
        roll_back(tx).await;
        return Err(not_stored("replace the password", error));
    }
    tx.commit().await.map_err(not_committed)
}

/// Checks every field, also after the first wrong one.
fn check(request: ResetRequest) -> Result<Valid, Vec<FieldError>> {
    let mut wrong = Wrong::default();
    let email = wrong.email(request.email.as_deref());
    let code = wrong.code(request.code.as_deref());
    let password = request.new_password.as_deref();
    let password = wrong.new_password(RequestField::NewPassword, password, email.as_ref());
    match (email, code, password) {
        (Some(email), Some(code), Some(password)) => Ok(Valid {
            email,
            code,
            password,
        }),
        _ => Err(wrong.0),
    }
}

/// If this fails, the adapter ends the transaction in another way.
async fn roll_back(tx: Locked) {
    let _ = tx.rollback().await;
}

const fn not_committed(error: CommitError) -> ResetError {
    match error {
        CommitError::RolledBack => ResetError::Unavailable,
        CommitError::OutcomeUnknown => ResetError::OutcomeUnknown,
    }
}

fn not_stored(step: &'static str, error: RepositoryError) -> ResetError {
    match error {
        RepositoryError::Unavailable => ResetError::Unavailable,
        other => failed(step, other),
    }
}

/// The request has long been answered.
fn not_prepared(step: &'static str, reason: impl std::error::Error) {
    warn!(step, %reason, "a code for a new password was not sent");
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> ResetError {
    error!(step, %reason, "a reset failed");
    ResetError::Failed
}

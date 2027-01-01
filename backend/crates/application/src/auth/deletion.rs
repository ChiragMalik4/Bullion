use std::future::ready;
use std::sync::Arc;

use domain::{AuditEntryId, Password};
use tracing::error;

use super::password_check::{NotPassed, PasswordAttempts};
use super::{Caller, FieldError, FieldProblem, LoginService, RequestField};
use crate::ports::{
    Clock, Deletion, DeletionOrder, IdGenerator, OwnCredentialReader, PasswordHasherError,
    RepositoryError, UserDeletion, UserDeletionError,
};
use crate::{ClientNetwork, TooMany};

/// Why the user was not deleted. Only after `OutcomeUnknown` they may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeletionError {
    Invalid(Vec<FieldError>),
    TooMany(TooMany),
    /// Also if the password was replaced since it was compared. Never says which.
    WrongPassword,
    /// The session has ended or the user does not exist any more. Never says which.
    Unauthenticated,
    /// The server is busy, or its database is away. Trying again may help.
    Unavailable,
    /// Everything of the user is deleted, or nothing. The server never tries again.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

pub struct DeletionPorts {
    pub credentials: Arc<dyn OwnCredentialReader>,
    pub deletion: Arc<dyn UserDeletion>,
    pub ids: Arc<dyn IdGenerator>,
    pub clock: Arc<dyn Clock>,
}

/// Deletes the user who asks for it and enters their password (ADR-0007, ADR-0010).
#[derive(Clone)]
pub struct UserDeletionService(Arc<Inner>);

struct Inner {
    /// The same as for the login.
    attempts: Arc<PasswordAttempts>,
    ports: DeletionPorts,
}

impl UserDeletionService {
    /// Shares the counters, the waiting places and the hasher of this login.
    pub fn new(logins: &LoginService, ports: DeletionPorts) -> Self {
        let attempts = logins.attempts();
        Self(Arc::new(Inner { attempts, ports }))
    }

    /// Holds no lock and no transaction until the password has been compared. Whether the
    /// session is live and the hash still current, only [`UserDeletion`] decides, which is
    /// asked once.
    pub async fn delete(
        &self,
        caller: Caller,
        password: Option<&str>,
        client: ClientNetwork,
    ) -> Result<(), DeletionError> {
        let password = check(password)?;
        let Inner { attempts, ports } = &*self.0;
        let own = ports.credentials.find_own(caller.user_id).await;
        let own = own.map_err(not_read)?;
        let own = own.ok_or(DeletionError::Unauthenticated)?;
        // The stored address, so that the attempt counts together with those of the login.
        let email = own.user.email.clone();
        let own = attempts.check(client, &email, password, ready(Ok(Some(own))));
        let own = own.await.map_err(not_passed)?;
        let order = DeletionOrder {
            user_id: caller.user_id,
            session_id: caller.session_id,
            compared: &own.password_hash,
            entry_id: AuditEntryId::from_uuid(ports.ids.new_id()),
            now: ports.clock.now(),
        };
        match ports.deletion.delete(&order).await {
            Ok(Deletion::Deleted) => Ok(()),
            Ok(Deletion::PasswordChanged) => Err(DeletionError::WrongPassword),
            Ok(Deletion::UnknownUser | Deletion::SessionNotLive) => {
                Err(DeletionError::Unauthenticated)
            }
            Err(UserDeletionError::Unavailable) => Err(DeletionError::Unavailable),
            Err(UserDeletionError::OutcomeUnknown) => Err(DeletionError::OutcomeUnknown),
            // The adapter has logged the reason.
            Err(UserDeletionError::Inconsistent) => Err(DeletionError::Failed),
        }
    }
}

/// As at the login, neither the minimum nor the list of common passwords applies.
fn check(password: Option<&str>) -> Result<Password, DeletionError> {
    let password = match password {
        None => Err(FieldProblem::Required),
        Some(text) => Password::enter(text).map_err(|_| FieldProblem::TooLong),
    };
    password.map_err(|problem| {
        let field = RequestField::Password;
        DeletionError::Invalid(vec![FieldError { field, problem }])
    })
}

fn not_passed(reason: NotPassed) -> DeletionError {
    match reason {
        NotPassed::TooMany(too_many) => DeletionError::TooMany(too_many),
        NotPassed::Wrong => DeletionError::WrongPassword,
        NotPassed::Read(error) => not_read(error),
        NotPassed::Compare(PasswordHasherError::Busy) => DeletionError::Unavailable,
        NotPassed::Compare(error) => failed("compare the password", error),
    }
}

fn not_read(error: RepositoryError) -> DeletionError {
    match error {
        RepositoryError::Unavailable => DeletionError::Unavailable,
        other => failed("read the user", other),
    }
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> DeletionError {
    error!(step, %reason, "a deletion failed");
    DeletionError::Failed
}

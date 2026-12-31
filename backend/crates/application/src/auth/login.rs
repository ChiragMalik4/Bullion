use std::sync::Arc;

use domain::{DeviceLabel, EmailAddress, Password};
use tracing::error;

use super::fields::Wrong;
use super::issue::Issuer;
use super::password_check::{NotPassed, PasswordAttempts};
use super::{FieldError, FieldProblem, RequestField, SessionTokens, UserProfile};
use crate::ports::{
    AccessTokens, Clock, CredentialReader, Credentials, IdGenerator, PasswordHasher,
    PasswordHasherError, Pause, RepositoryError, SecretGenerator, SessionStart, SessionStore,
    SessionStoreError,
};
use crate::{ClientNetwork, RateLimiter, TooMany};

/// What a user sent to sign in. Nothing of it has been checked, and a missing field is
/// `None`. Contains a password, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct LoginRequest {
    pub email: Option<String>,
    pub password: Option<String>,
    pub device_label: Option<String>,
}

/// Why nobody was signed in. Only after `OutcomeUnknown` something may have been stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginError {
    /// Every wrong field, in the order of the request.
    Invalid(Vec<FieldError>),
    TooMany(TooMany),
    /// The password is wrong or there is no such user. Never says which.
    WrongCredentials,
    /// The server is busy, or its database is away. Trying again may help.
    Unavailable,
    /// There may be a session whose tokens nobody has. The user may sign in again.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

/// A user on one device.
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub user: UserProfile,
    pub tokens: SessionTokens,
}

pub struct LoginPorts {
    pub credentials: Arc<dyn CredentialReader>,
    pub sessions: Arc<dyn SessionStore>,
    pub passwords: Arc<dyn PasswordHasher>,
    pub tokens: Arc<dyn AccessTokens>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub ids: Arc<dyn IdGenerator>,
    pub clock: Arc<dyn Clock>,
    pub pause: Arc<dyn Pause>,
}

/// Signs users in with email address and password (ADR-0006, ADR-0010).
#[derive(Clone)]
pub struct LoginService(Arc<Inner>);

struct Inner {
    /// The only way to compare a password here, so none is compared without being counted.
    attempts: Arc<PasswordAttempts>,
    credentials: Arc<dyn CredentialReader>,
    sessions: Arc<dyn SessionStore>,
    tokens: Arc<dyn AccessTokens>,
    secrets: Arc<dyn SecretGenerator>,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
}

/// A request whose fields are all right.
struct Valid {
    email: EmailAddress,
    password: Password,
    device_label: Option<DeviceLabel>,
}

impl LoginService {
    pub fn new(limiter: Arc<RateLimiter>, ports: LoginPorts) -> Self {
        let attempts = PasswordAttempts::new(limiter, ports.passwords, ports.pause);
        Self(Arc::new(Inner {
            attempts: Arc::new(attempts),
            credentials: ports.credentials,
            sessions: ports.sessions,
            tokens: ports.tokens,
            secrets: ports.secrets,
            ids: ports.ids,
            clock: ports.clock,
        }))
    }

    /// For the deletion, which counts together with this login.
    pub(super) fn attempts(&self) -> Arc<PasswordAttempts> {
        self.0.attempts.clone()
    }

    /// An unknown address goes through every step that a known one does.
    pub async fn login(
        &self,
        request: LoginRequest,
        client: ClientNetwork,
    ) -> Result<SignedIn, LoginError> {
        let Valid {
            email,
            password,
            device_label,
        } = check(request).map_err(LoginError::Invalid)?;
        let find = self.0.credentials.find_credentials(&email);
        let compared = self.0.attempts.check(client, &email, password, find);
        let compared = compared.await.map_err(not_passed)?;
        self.start(compared, device_label).await
    }

    /// Everything that can fail comes before the session is stored, which is never repeated.
    async fn start(
        &self,
        Credentials {
            user,
            password_hash,
        }: Credentials,
        device_label: Option<DeviceLabel>,
    ) -> Result<SignedIn, LoginError> {
        let ports = &*self.0;
        let refresh_token = ports.secrets.refresh_token();
        let refresh_token = refresh_token.map_err(|e| failed("make a refresh token", e))?;
        let issuer = Issuer {
            tokens: &*ports.tokens,
            secrets: &*ports.secrets,
            ids: &*ports.ids,
        };
        let started = issuer.start(user.id, device_label, refresh_token, ports.clock.now());
        let (session, tokens) = started.map_err(|e| failed("calculate a time", e))?;
        match ports
            .sessions
            .start(user.id, &password_hash, &session)
            .await
        {
            Ok(SessionStart::Started) => Ok(SignedIn { user, tokens }),
            // The password was replaced or the user deleted since it was compared (M6-2).
            Ok(SessionStart::PasswordChanged) => Err(LoginError::WrongCredentials),
            Err(SessionStoreError::OutcomeUnknown) => Err(LoginError::OutcomeUnknown),
            Err(SessionStoreError::Repository(error)) => Err(match error {
                RepositoryError::Unavailable => LoginError::Unavailable,
                other => failed("store the session", other),
            }),
        }
    }
}

fn not_passed(reason: NotPassed) -> LoginError {
    match reason {
        NotPassed::TooMany(too_many) => LoginError::TooMany(too_many),
        NotPassed::Wrong => LoginError::WrongCredentials,
        NotPassed::Read(RepositoryError::Unavailable) => LoginError::Unavailable,
        NotPassed::Read(error) => failed("read the user", error),
        NotPassed::Compare(PasswordHasherError::Busy) => LoginError::Unavailable,
        NotPassed::Compare(error) => failed("compare the password", error),
    }
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> LoginError {
    error!(step, %reason, "a login failed");
    LoginError::Failed
}

/// Checks every field, also after the first wrong one.
fn check(request: LoginRequest) -> Result<Valid, Vec<FieldError>> {
    let mut wrong = Wrong::default();
    let email = wrong.email(request.email.as_deref());
    // Neither the minimum nor the list of common passwords applies: such a password is just
    // wrong.
    let password = match request.password {
        None => Err(FieldProblem::Required),
        Some(text) => Password::enter(&text).map_err(|_| FieldProblem::TooLong),
    };
    let password = password.map_err(|problem| wrong.add(RequestField::Password, problem));
    let device_label = wrong.device_label(request.device_label.as_deref());
    match (email, password) {
        (Some(email), Ok(password)) if wrong.0.is_empty() => Ok(Valid {
            email,
            password,
            device_label,
        }),
        _ => Err(wrong.0),
    }
}

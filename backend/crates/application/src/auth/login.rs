use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use domain::policy::LOGINS_WAITING;
use domain::{DeviceLabel, EmailAddress, Password, PasswordHash};
use tracing::error;

use super::fields::Wrong;
use super::issue::Issuer;
use super::{FieldError, FieldProblem, RequestField, SessionTokens, UserProfile};
use crate::ports::{
    AccessTokens, Clock, CredentialReader, IdGenerator, PasswordCheck, PasswordHasher,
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
    /// The same limiter as for all other requests.
    limiter: Arc<RateLimiter>,
    waiting: Waiting,
    ports: LoginPorts,
}

/// How many logins wait for their delay.
#[derive(Default)]
struct Waiting(AtomicUsize);

/// The place of one waiting login, free again however its request ends.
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

/// A request whose fields are all right.
struct Valid {
    email: EmailAddress,
    password: Password,
    device_label: Option<DeviceLabel>,
}

impl LoginService {
    pub fn new(limiter: Arc<RateLimiter>, ports: LoginPorts) -> Self {
        Self(Arc::new(Inner {
            limiter,
            waiting: Waiting::default(),
            ports,
        }))
    }

    /// An unknown address goes through every step that a known one does.
    ///
    /// The attempt counts as failed from its start, also if the request is cancelled, and is
    /// forgiven unless a password was compared and is wrong.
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
        let Inner { limiter, ports, .. } = &*self.0;
        let attempt = limiter.begin_login(client, &email);
        let attempt = attempt.map_err(LoginError::TooMany)?;
        self.delay(attempt.delay).await;
        let compared = compare(ports, &email, password).await;
        if !matches!(compared, Err(LoginError::WrongCredentials)) {
            limiter.forgive(attempt);
        }
        self.start(compared?, device_label).await
    }

    /// Holds nothing but a place meanwhile. Without a free place, only the delay is skipped.
    async fn delay(&self, delay: Duration) {
        if delay.is_zero() {
            return;
        }
        if let Some(_place) = self.0.waiting.enter() {
            self.0.ports.pause.wait(delay).await;
        }
    }

    /// Everything that can fail comes before the session is stored, which is never repeated.
    async fn start(
        &self,
        Compared { user, hash }: Compared,
        device_label: Option<DeviceLabel>,
    ) -> Result<SignedIn, LoginError> {
        let ports = &self.0.ports;
        let refresh_token = ports.secrets.refresh_token();
        let refresh_token = refresh_token.map_err(|e| failed("make a refresh token", e))?;
        let issuer = Issuer {
            tokens: &*ports.tokens,
            secrets: &*ports.secrets,
            ids: &*ports.ids,
        };
        let started = issuer.start(user.id, device_label, refresh_token, ports.clock.now());
        let (session, tokens) = started.map_err(|e| failed("calculate a time", e))?;
        match ports.sessions.start(user.id, &hash, &session).await {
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

/// A user whose password was right, and the hash that it was compared with.
struct Compared {
    user: UserProfile,
    hash: PasswordHash,
}

/// Finds the user and compares the password. For an unknown address, the hasher does the same
/// work.
async fn compare(
    ports: &LoginPorts,
    email: &EmailAddress,
    password: Password,
) -> Result<Compared, LoginError> {
    let found = ports.credentials.find_credentials(email).await;
    let found = found.map_err(|error| match error {
        RepositoryError::Unavailable => LoginError::Unavailable,
        other => failed("read the user", other),
    })?;
    let hash = found.as_ref().map(|found| found.password_hash.clone());
    let checked = ports.passwords.verify(password, hash).await;
    let checked = checked.map_err(|error| match error {
        PasswordHasherError::Busy => LoginError::Unavailable,
        PasswordHasherError::Failed => failed("compare the password", error),
    })?;
    match (checked, found) {
        // An outdated hash stays as it is until the costs change for the first time (M6-3).
        (PasswordCheck::Correct { .. }, Some(found)) => Ok(Compared {
            user: found.user,
            hash: found.password_hash,
        }),
        _ => Err(LoginError::WrongCredentials),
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

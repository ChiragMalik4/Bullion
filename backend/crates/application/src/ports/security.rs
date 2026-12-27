use async_trait::async_trait;
use domain::{
    AccessClaims, AccessToken, CodeHash, CodeSubject, EmailCode, Password, PasswordHash,
    RefreshToken, RefreshTokenHash,
};
use thiserror::Error;

/// Turns passwords into hashes that cannot be turned back. One hash is slow on purpose and
/// must not block the threads that serve requests.
#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash(&self, password: Password) -> Result<PasswordHash, PasswordHasherError>;

    /// Compares a password with the stored hash of a user. For an unknown user, pass `None`:
    /// this does the same work and is always [`PasswordCheck::Wrong`], so that the time does
    /// not reveal who has an account.
    async fn verify(
        &self,
        password: Password,
        stored: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordCheck {
    Wrong,
    Correct {
        /// The hash was made with other costs than today. Make a new one while the password is
        /// known.
        is_outdated: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PasswordHasherError {
    /// Too many passwords at the same time. Nothing was compared, so this is not a failed
    /// login; the request may be repeated.
    #[error("too many passwords are being checked")]
    Busy,
    #[error("the password cannot be hashed or its stored hash cannot be read")]
    Failed,
}

/// Signs and checks access tokens.
pub trait AccessTokens: Send + Sync {
    fn issue(&self, claims: &AccessClaims) -> AccessToken;

    fn verify(&self, token: &str) -> Result<AccessClaims, AccessTokenError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AccessTokenError {
    /// Bullion's own token, but too old. The app should refresh it.
    #[error("the access token has expired")]
    Expired,
    /// Anything else. Never says what is wrong with it.
    #[error("the access token is not valid")]
    Invalid,
}

/// The only source of secrets. Unlike an `IdGenerator`, nothing about them can be predicted.
pub trait SecretGenerator: Send + Sync {
    fn refresh_token(&self) -> Result<RefreshToken, SecretError>;

    /// The form in which a refresh token is stored and found.
    fn refresh_token_hash(&self, token: &RefreshToken) -> RefreshTokenHash;

    /// Every code from 000000 to 999999 is equally likely.
    fn email_code(&self) -> Result<EmailCode, SecretError>;
}

/// The operating system gave no random values. There is no replacement for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("no secure random values are available")]
pub struct SecretError;

/// Hashes email codes with a key, and is the only place that compares them.
pub trait CodeHasher: Send + Sync {
    fn hash(&self, subject: CodeSubject, code: &EmailCode) -> CodeHash;

    /// Whether `stored` is the hash of this code for this user and purpose. Takes the same time
    /// wherever the first difference is, and does the same work without a stored hash. The
    /// answer never says what was wrong.
    fn matches(&self, subject: CodeSubject, code: &EmailCode, stored: Option<&CodeHash>) -> bool;
}

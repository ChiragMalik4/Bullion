//! Password hashing, access tokens, codes and random secrets (ADR-0010).
//!
//! The numbers are in `domain::policy`. No error or log line here contains a secret.

mod codes;
#[cfg(feature = "dev-email")]
mod dev_email;
mod keys;
mod passwords;
mod secrets;
mod tokens;

pub use codes::HmacCodeHasher;
#[cfg(feature = "dev-email")]
pub use dev_email::DevFileEmailSender;
pub use keys::KeyProblem;
pub use passwords::Argon2PasswordHasher;
pub use secrets::SystemSecrets;
pub use tokens::{AccessTokenKeyError, Ed25519AccessTokens};

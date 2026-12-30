//! Rules of authentication: email addresses, passwords, codes and access claims.
//!
//! Every approved number is in [`policy`]. The cryptography is behind ports.

mod access;
mod codes;
mod email;
mod password;
pub mod policy;
mod secret;

pub use access::AccessClaims;
pub use codes::next_email_allowed_at;
pub use codes::{
    ActiveCode, CodeDecision, CodeHash, CodeHistory, CodePurpose, CodeSubject, EMAILS_THAT_COUNT,
    EmailCode,
};
pub use email::EmailAddress;
pub use password::{Password, PasswordError};
pub use secret::{AccessToken, PasswordHash, RefreshToken, RefreshTokenHash};

use async_trait::async_trait;
use domain::{CodePurpose, EmailAddress, EmailCode};
use thiserror::Error;

/// Sends emails. Must be called after the transaction, never inside it.
///
/// An implementation must never write an address or a code to a log.
#[async_trait]
pub trait EmailSender: Send + Sync {
    async fn send_code(&self, email: &CodeEmail) -> Result<(), EmailSenderError>;
}

/// An email with a six-digit code.
#[derive(Debug, Clone)]
pub struct CodeEmail {
    pub to: EmailAddress,
    pub purpose: CodePurpose,
    pub code: EmailCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the email could not be sent")]
pub struct EmailSenderError;

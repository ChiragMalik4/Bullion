//! What registration, verification and reset have in common: making a code and sending it.

use std::sync::Arc;

use domain::{
    AuditEntryId, CodeDecision, CodeHistory, CodePurpose, CodeSubject, EmailAddress, EmailCode,
    EmailCodeId, UserId, WrongCodeId,
};
use time::OffsetDateTime;

use crate::ports::{
    Background, BackgroundPlace, CodeEmail, CodeHasher, CodeRecord, CommitError, Delivery,
    EmailSender, IdGenerator, NewCode, SecretError, SecretGenerator, Work, WrongCode,
};

/// Makes codes and sends them in the background.
#[derive(Clone)]
pub struct CodePorts {
    pub hasher: Arc<dyn CodeHasher>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub ids: Arc<dyn IdGenerator>,
    /// `None` if this server cannot send emails.
    pub sender: Option<Arc<dyn EmailSender>>,
    pub background: Arc<dyn Background>,
}

/// A code that can be stored, and the email that will carry it.
pub(super) struct Prepared {
    pub code: NewCode,
    email: CodeEmail,
}

/// Why no email can be sent now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CannotSend {
    /// Depends only on the settings of this server.
    NoSender,
    /// Every place in the background is taken.
    Busy,
}

impl CodePorts {
    /// Asks neither the database nor anybody else.
    pub(super) fn reserve(&self, request_id: &str) -> Result<Reserved, CannotSend> {
        let sender = self.sender.clone().ok_or(CannotSend::NoSender)?;
        let place = self.background.reserve(request_id);
        let place = place.ok_or(CannotSend::Busy)?;
        Ok(Reserved { place, sender })
    }

    /// Compares a code with what is stored. Without a usable code, this does the same work for
    /// nothing. Whoever calls it has locked the user and stores what follows from it.
    pub(super) fn decide(
        &self,
        subject: CodeSubject,
        code: &EmailCode,
        history: &CodeHistory,
        now: OffsetDateTime,
    ) -> CodeDecision {
        let is_right = self.hasher.matches(subject, code, history.candidate(now));
        history.clone().attempt(is_right, now)
    }

    pub(super) fn wrong(&self, now: OffsetDateTime) -> WrongCode {
        WrongCode {
            id: WrongCodeId::from_uuid(self.ids.new_id()),
            attempted_at: now,
        }
    }

    pub(super) fn record(&self, request_id: &str, now: OffsetDateTime) -> CodeRecord {
        CodeRecord {
            id: AuditEntryId::from_uuid(self.ids.new_id()),
            request_id: request_id.to_owned(),
            created_at: now,
        }
    }

    pub(super) fn prepare(
        &self,
        user_id: UserId,
        to: EmailAddress,
        purpose: CodePurpose,
        now: OffsetDateTime,
    ) -> Result<Prepared, SecretError> {
        let code = self.secrets.email_code()?;
        let subject = CodeSubject { user_id, purpose };
        Ok(Prepared {
            code: NewCode {
                id: EmailCodeId::from_uuid(self.ids.new_id()),
                hash: self.hasher.hash(subject, &code),
                created_at: now,
            },
            email: CodeEmail { to, purpose, code },
        })
    }
}

/// A sender and a place for its work, so that an email can really follow.
pub(super) struct Reserved {
    pub place: Box<dyn BackgroundPlace>,
    pub sender: Arc<dyn EmailSender>,
}

impl Reserved {
    /// Commits in the background, which sends the email only after that is confirmed.
    pub fn deliver(
        self,
        commit: Work<Result<(), CommitError>>,
        prepared: Prepared,
    ) -> Work<Result<(), CommitError>> {
        self.place.deliver(delivery(self.sender, commit, prepared))
    }
}

/// The only place where the text of a code goes to a sender.
pub(super) fn delivery(
    sender: Arc<dyn EmailSender>,
    commit: Work<Result<(), CommitError>>,
    prepared: Prepared,
) -> Delivery {
    let email = prepared.email;
    Delivery {
        commit,
        email: Box::pin(async move { sender.send_code(&email).await }),
    }
}

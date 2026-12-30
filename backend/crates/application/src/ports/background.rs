//! Work that goes on after its request, above all sending emails (M6-6, ADR-0010).

use std::pin::Pin;

use super::{CommitError, EmailSenderError};

/// Something to be done later. Dropping it before it began undoes everything it owns.
pub type Work<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A transaction that is ready to be committed, and the email about it.
pub struct Delivery {
    pub commit: Work<Result<(), CommitError>>,
    /// Started only after `commit` has confirmed that everything is stored. Whoever makes a
    /// `Delivery` cannot start it in another way.
    pub email: Work<Result<(), EmailSenderError>>,
}

/// A limited number of tasks that do not end when their request does. Nothing in it is ever
/// repeated, and nothing survives the end of the server.
pub trait Background: Send + Sync {
    /// Keeps a place for one task, or `None` if all are taken or the server is stopping. Must
    /// be called before the transaction starts. `request_id` is for the log.
    fn reserve(&self, request_id: &str) -> Option<Box<dyn BackgroundPlace>>;
}

/// A place that is free again when its owner drops it: the request before it hands over the
/// work, the task afterwards.
pub trait BackgroundPlace: Send {
    /// Hands over a transaction and its email at the moment of the call. From then on the task
    /// owns both, even if the result is never waited for.
    ///
    /// The task commits at once and reports the result before it does anything else. It is
    /// `OutcomeUnknown` if the task ended without a report. Then, after a confirmed commit only,
    /// the email waits for its turn and is sent once, within a time limit.
    fn deliver(self: Box<Self>, delivery: Delivery) -> Work<Result<(), CommitError>>;

    /// Hands over everything, from the first question to the database to the email. Nobody
    /// learns the result. `None` means that there is nothing to store or send.
    fn prepare_and_deliver(self: Box<Self>, prepare: Work<Option<Delivery>>);
}

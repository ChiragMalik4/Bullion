use std::sync::{Mutex, PoisonError};

use crate::ports::{CommitError, RepositoryError};

/// A commit whose result does not reach the caller. Both cases return
/// `OutcomeUnknown`; only a later read shows which one happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommitFault {
    /// The connection failed after the database had committed.
    LostAfterStoring,
    /// The connection failed before the database committed.
    LostBeforeStoring,
}

/// Failures that a test has planned. Each happens once.
#[derive(Debug, Default)]
pub(super) struct Faults(Mutex<Planned>);

#[derive(Debug, Default)]
struct Planned {
    begin: bool,
    /// How many repository operations still succeed before one fails.
    operation: Option<usize>,
    commit: Option<CommitFault>,
}

impl Faults {
    fn planned(&self) -> std::sync::MutexGuard<'_, Planned> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn plan_begin(&self) {
        self.planned().begin = true;
    }

    pub fn plan_operation(&self, successes_before: usize) {
        self.planned().operation = Some(successes_before);
    }

    pub fn plan_commit(&self, fault: CommitFault) {
        self.planned().commit = Some(fault);
    }

    /// Whether starting a transaction fails now.
    pub fn begin(&self) -> bool {
        std::mem::take(&mut self.planned().begin)
    }

    pub fn operation(&self) -> Result<(), RepositoryError> {
        let mut planned = self.planned();
        match planned.operation {
            Some(0) => {
                planned.operation = None;
                Err(RepositoryError::Unavailable)
            }
            Some(left) => {
                planned.operation = Some(left - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Runs `store` unless the planned fault says that nothing was stored.
    pub fn commit(&self, store: impl FnOnce()) -> Result<(), CommitError> {
        let fault = self.planned().commit.take();
        if fault != Some(CommitFault::LostBeforeStoring) {
            store();
        }
        match fault {
            None => Ok(()),
            Some(_) => Err(CommitError::OutcomeUnknown),
        }
    }
}

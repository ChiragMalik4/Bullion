use std::sync::{Mutex, PoisonError};

use domain::ProviderCode;

use crate::ports::{ProviderError, ProviderErrorKind};
use crate::{Capability, UnavailableReason};

/// How a fake provider behaves. May change while a test runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Working,
    /// Declares itself unavailable and refuses every operation.
    Unavailable(UnavailableReason),
    /// Claims to work, but every operation fails.
    Failing(ProviderErrorKind),
}

#[derive(Debug)]
pub(super) struct Switch {
    provider: ProviderCode,
    mode: Mutex<Mode>,
}

impl Switch {
    pub fn working(code: &str) -> Self {
        Self {
            provider: ProviderCode::new(code).unwrap(),
            mode: Mutex::new(Mode::Working),
        }
    }

    pub fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
    }

    pub fn capability<T>(&self, features: impl FnOnce() -> T) -> Capability<T> {
        match *self.mode.lock().unwrap_or_else(PoisonError::into_inner) {
            Mode::Unavailable(reason) => Capability::Unavailable(reason),
            Mode::Working | Mode::Failing(_) => Capability::Available(features()),
        }
    }

    pub fn check(&self) -> Result<(), ProviderError> {
        match *self.mode.lock().unwrap_or_else(PoisonError::into_inner) {
            Mode::Working => Ok(()),
            Mode::Failing(kind) => Err(self.error(kind)),
            Mode::Unavailable(reason) => Err(self.error(refusal(reason))),
        }
    }

    pub fn error(&self, kind: ProviderErrorKind) -> ProviderError {
        ProviderError {
            kind,
            provider: self.provider.clone(),
            retryable: matches!(
                kind,
                ProviderErrorKind::Timeout
                    | ProviderErrorKind::RateLimited
                    | ProviderErrorKind::Unavailable
            ),
        }
    }
}

/// `Unsupported` for what will not work, `Unavailable` for what may work later.
fn refusal(reason: UnavailableReason) -> ProviderErrorKind {
    match reason {
        UnavailableReason::NotImplemented
        | UnavailableReason::Disabled
        | UnavailableReason::NotSupported => ProviderErrorKind::Unsupported,
        UnavailableReason::Starting | UnavailableReason::DependencyUnavailable => {
            ProviderErrorKind::Unavailable
        }
    }
}

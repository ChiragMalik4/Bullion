//! Whether the server can answer requests, and separately what works (OQ-092).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ApprovedProviders, FeatureReport};

/// Exists only with approved providers, so their configuration needs no check of its own.
/// Shows what the providers can do, but never hands them out.
pub struct ReadinessService {
    providers: Arc<ApprovedProviders>,
    stopping: AtomicBool,
}

/// The answer at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// About the server only. A feature that does not work never changes it.
    pub is_ready: bool,
    pub features: FeatureReport,
}

impl ReadinessService {
    pub const fn new(providers: Arc<ApprovedProviders>) -> Self {
        Self {
            providers,
            stopping: AtomicBool::new(false),
        }
    }

    /// From now on the server is not ready. There is no way back.
    pub fn begin_shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
    }

    pub fn check(&self) -> Readiness {
        Readiness {
            is_ready: !self.stopping.load(Ordering::Acquire),
            features: self.providers.feature_report(),
        }
    }
}

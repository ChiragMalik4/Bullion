//! Whether the server can answer requests, and separately what works (OQ-092).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ApprovedProviders, FeatureReport};

/// Exists only with approved providers, so their configuration needs no check of its own.
/// Shows what the providers can do, but never hands them out.
pub struct ReadinessService {
    providers: Arc<ApprovedProviders>,
    stopping: AtomicBool,
    database_works: AtomicBool,
}

/// The answer at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// About the server only. A feature that does not work never changes it.
    pub is_ready: bool,
    /// Whether the database answered the last time it was asked.
    pub database_works: bool,
    pub features: FeatureReport,
}

impl ReadinessService {
    /// The server connects to the database before it makes its services.
    pub const fn new(providers: Arc<ApprovedProviders>) -> Self {
        Self {
            providers,
            stopping: AtomicBool::new(false),
            database_works: AtomicBool::new(true),
        }
    }

    /// From now on the server is not ready. There is no way back.
    pub fn begin_shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
    }

    /// The result of the latest check. A lost database can come back.
    pub fn report_database(&self, works: bool) {
        self.database_works.store(works, Ordering::Release);
    }

    pub fn check(&self) -> Readiness {
        let database_works = self.database_works.load(Ordering::Acquire);
        Readiness {
            is_ready: database_works && !self.stopping.load(Ordering::Acquire),
            database_works,
            features: self.providers.feature_report(),
        }
    }
}

use std::sync::Arc;

use application::{ReadinessService, RequestIdService};

/// What the handlers and the middleware may use: services only.
#[derive(Clone)]
pub struct AppState {
    pub(crate) readiness: Arc<ReadinessService>,
    pub(crate) request_ids: RequestIdService,
}

impl AppState {
    pub const fn new(readiness: Arc<ReadinessService>, request_ids: RequestIdService) -> Self {
        Self {
            readiness,
            request_ids,
        }
    }
}

use std::sync::Arc;

use uuid::Uuid;

use crate::ports::IdGenerator;

/// Makes the IDs of incoming requests, so that the interface layer needs no port.
#[derive(Clone)]
pub struct RequestIdService {
    ids: Arc<dyn IdGenerator>,
}

impl RequestIdService {
    pub fn new(ids: Arc<dyn IdGenerator>) -> Self {
        Self { ids }
    }

    pub fn new_id(&self) -> Uuid {
        self.ids.new_id()
    }
}

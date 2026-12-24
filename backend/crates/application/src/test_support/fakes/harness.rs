use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::{InstrumentId, OrderId, OrderStatus, SecurityId, UserId};

use super::InMemoryStore;
use crate::ports::{AccountPersistence, RegistrationUnitOfWorkFactory};
use crate::test_support::contracts::{PersistenceHarness, TradingHarness};

/// Runs every contract suite against the fakes.
pub struct FakeHarness {
    store: InMemoryStore,
}

impl FakeHarness {
    pub fn new(lock_limit: Duration) -> Self {
        let store = InMemoryStore::new(lock_limit);
        Self { store }
    }

    /// The store, to plan failures.
    pub fn store(&self) -> &InMemoryStore {
        &self.store
    }
}

#[async_trait]
impl PersistenceHarness for FakeHarness {
    fn persistence(&self) -> Arc<dyn AccountPersistence> {
        Arc::new(self.store.clone())
    }

    fn registration(&self) -> Arc<dyn RegistrationUnitOfWorkFactory> {
        Arc::new(self.store.clone())
    }

    fn lock_limit(&self) -> Duration {
        self.store.lock_limit()
    }

    async fn prepare_user(&self, id: UserId) {
        self.store.add_user(id);
    }
}

#[async_trait]
impl TradingHarness for FakeHarness {
    async fn prepare_listing(&self, id: InstrumentId, security_id: SecurityId) {
        self.store.add_listing(id, security_id);
    }

    async fn order_history(&self, id: OrderId) -> Vec<(Option<OrderStatus>, OrderStatus)> {
        self.store.order_history(id)
    }
}

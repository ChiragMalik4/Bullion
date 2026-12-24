//! In-memory adapters for tests.

mod faults;
mod repositories;
mod store;
mod support;
mod transactions;

pub use faults::CommitFault;
pub use store::InMemoryStore;
pub use support::{FixedClock, FixedQuotes, SequentialIds};

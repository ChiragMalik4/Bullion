//! In-memory adapters for tests.

mod faults;
mod harness;
mod repositories;
mod store;
mod support;
mod transactions;

#[cfg(test)]
mod tests;

pub use faults::CommitFault;
pub use harness::FakeHarness;
pub use store::InMemoryStore;
pub use support::{FixedClock, FixedQuotes, SequentialIds};

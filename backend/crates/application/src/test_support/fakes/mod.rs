//! In-memory adapters for tests.

mod account;
mod background;
mod cleanup;
mod codes;
mod deletion;
mod execution;
mod faults;
mod harness;
mod historical;
mod instrument;
mod live;
mod mode;
mod repositories;
mod security;
mod sessions;
mod steered;
mod store;
mod support;
mod transactions;

#[cfg(test)]
mod tests;

pub use account::FakeAccountProvider;
pub use background::FakeBackground;
pub use execution::{FakeExecutionProvider, PlannedExecution};
pub use faults::CommitFault;
pub use harness::{FakeHarness, UnavailableFakes};
pub use historical::FakeHistoricalProvider;
pub use instrument::FakeInstrumentProvider;
pub use live::FakeLiveProvider;
pub use mode::Mode;
pub use security::{
    FakeAccessTokens, FakeCodeHasher, FakePasswordHasher, ManualClock, RecordingEmails,
    RecordingPause, SequentialSecrets,
};
pub use steered::{Point, SteeredBackground};
pub use store::{InMemoryStore, RegisteredUser};
pub use support::{FixedClock, FixedQuotes, SequentialIds};

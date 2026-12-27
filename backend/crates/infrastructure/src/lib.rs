//! Adapters that implement the ports defined in `application`.
//!
//! Must not depend on `api` or `server`.

mod clock;
mod database;
mod ids;
mod providers;

// Approved dependency (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace this line with real imports when the simulator gains code.
use simulator as _;

pub use clock::SystemClock;
pub use database::{
    Database, DatabaseAccess, DatabaseError, MigrationError, SchemaProblem, migrate,
};
pub use ids::UuidV7Generator;
pub use providers::{
    LocalInstrumentAdapter, PaperExecutionAdapter, SimulatedLiveAdapter, SyntheticHistoryAdapter,
    VirtualAccountAdapter,
};

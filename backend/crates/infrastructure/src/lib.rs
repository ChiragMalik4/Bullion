//! Adapters that implement the ports defined in `application`.
//!
//! Must not depend on `api` or `server`.

mod background;
mod clock;
mod database;
mod ids;
mod providers;
mod security;

// Approved dependency (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace this line with real imports when the simulator gains code.
use simulator as _;

pub use background::TokioBackground;
pub use clock::{SystemClock, SystemMonotonicClock, TokioPause};
pub use database::{
    AccountLimits, Database, DatabaseAccess, DatabaseError, MigrationError, PostgresAccounts,
    PostgresCleanUp, PostgresCodes, PostgresCredentials, PostgresDeletion, PostgresOwnCredentials,
    PostgresSessions, PostgresUsers, SchemaProblem, migrate,
};
pub use ids::UuidV7Generator;
pub use providers::{
    LocalInstrumentAdapter, PaperExecutionAdapter, SimulatedLiveAdapter, SyntheticHistoryAdapter,
    VirtualAccountAdapter,
};
#[cfg(feature = "dev-email")]
pub use security::DevFileEmailSender;
pub use security::{
    AccessTokenKeyError, Argon2PasswordHasher, Ed25519AccessTokens, HmacCodeHasher, KeyProblem,
    SystemSecrets,
};

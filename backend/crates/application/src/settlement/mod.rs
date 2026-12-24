//! Settlement of executed orders.
//!
//! Holds only the access handle so far. `SettlementService`, the only component that
//! may open it, belongs in this module and arrives with the trading engine.

mod access;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod contract;

pub use access::SettlementAccess;

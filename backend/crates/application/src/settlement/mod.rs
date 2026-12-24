//! Settlement of executed orders.
//!
//! Holds only the access handle so far. `SettlementService`, the only component that
//! may open it, belongs in this module and arrives with the trading engine.

mod access;

pub use access::SettlementAccess;

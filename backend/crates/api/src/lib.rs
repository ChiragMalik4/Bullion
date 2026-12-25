//! HTTP interface. The WebSocket interface follows in Phase 6.
//!
//! Receives services, never ports, repositories or transactions (ARCHITECTURE §7.2).
//! Must not depend on `infrastructure`, `simulator` or `server`.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no endpoint takes a body before Phase 3")
)]
mod body;
mod health;
mod openapi;
mod problem;
mod request_id;
mod request_log;
mod router;
mod state;
#[cfg(test)]
mod tests;

// Approved dependency (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace this line with real imports when an endpoint uses domain types.
use domain as _;

pub use health::{feature_name, reason_name};
pub use openapi::openapi_json;
pub use router::router;
pub use state::AppState;

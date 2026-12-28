//! HTTP interface. The WebSocket interface follows in Phase 6.
//!
//! Receives services, never ports, repositories or transactions (ARCHITECTURE §7.2).
//! Must not depend on `infrastructure`, `simulator` or `server`.

mod access;
mod auth;
mod body;
mod client;
mod health;
mod openapi;
mod problem;
mod request_id;
mod request_log;
mod router;
mod state;
#[cfg(test)]
mod tests;

// Approved dependency (ARCHITECTURE §16). The services hand out its types, which need no
// name here so far.
use domain as _;

pub use client::PeerAddress;
pub use health::{feature_name, reason_name};
pub use openapi::openapi_json;
pub use router::router;
pub use state::AppState;

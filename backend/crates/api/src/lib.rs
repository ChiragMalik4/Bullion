//! HTTP interface. The WebSocket interface follows in Phase 6.
//!
//! Receives services, never ports, repositories or transactions (ARCHITECTURE §7.2).
//! Must not depend on `infrastructure`, `simulator` or `server`.

mod access;
mod auth;
mod body;
mod client;
mod codes;
mod health;
mod openapi;
mod page;
mod problem;
mod request_id;
mod request_log;
mod router;
mod sessions;
mod state;
#[cfg(test)]
mod tests;

pub use client::PeerAddress;
pub use health::{feature_name, reason_name};
pub use openapi::openapi_json;
pub use router::router;
pub use state::{AppServices, AppState};

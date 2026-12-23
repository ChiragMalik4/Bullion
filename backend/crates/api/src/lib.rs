//! HTTP and WebSocket interface.
//!
//! Must not depend on `infrastructure`, `simulator` or `server`.

// Approved dependencies (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace each line with real imports when the crate gains code.
use application as _;
use domain as _;

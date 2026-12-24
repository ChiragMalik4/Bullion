//! Fakes and contract tests. Compiled for tests only, through the `test-support`
//! feature; never part of the server, and no setting can select a fake.
//!
//! - [`fakes`]: in-memory adapters for every port.
//! - [`contracts`]: what every adapter must do, as test functions that work with any of
//!   them.
//! - [`samples`]: valid records to test with.
//!
//! The fakes show that the ports can be implemented as documented and that the contract
//! tests can be passed. They prove nothing about PostgreSQL: real row locks, isolation
//! and lost connections need the same contract tests run against a real database.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code, although it is also compiled as a library"
)]

pub mod contracts;
pub mod fakes;
pub mod samples;

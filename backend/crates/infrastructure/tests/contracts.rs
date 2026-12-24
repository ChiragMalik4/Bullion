//! Runs the contract suites the way a real adapter in this crate will: from outside
//! `application`, on several threads and in real time.
//!
//! The adapters are still the in-memory fakes, so nothing here says anything about
//! PostgreSQL. Its adapters replace the fakes in Phases 3 and 7.

use std::time::Duration;

use application::test_support::contracts;
use application::test_support::fakes::FakeHarness;

macro_rules! run {
    ($suite:ident :: $case:ident) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $case() {
            let harness = FakeHarness::new(Duration::from_millis(200));
            contracts::in_time(contracts::$suite::$case(&harness)).await;
        }
    };
}

mod account_persistence {
    use super::*;
    application::account_persistence_contract!(run);
}

mod trading_persistence {
    use super::*;
    application::trading_persistence_contract!(run);
}

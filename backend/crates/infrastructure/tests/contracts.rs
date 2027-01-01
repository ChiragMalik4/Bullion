//! Runs the contract suites the way a real adapter in this crate will: from outside
//! `application`, on several threads and in real time.
//!
//! The adapters are the in-memory fakes, so nothing here says anything about PostgreSQL.
//! The same cases run with its adapter in `tests/postgres`, except for those that wait for
//! Phase 7 (`tests/postponed`).

use std::time::Duration;

use application::UnavailableReason;
use application::test_support::contracts;
use application::test_support::fakes::{FakeHarness, UnavailableFakes};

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

mod user_persistence {
    use super::*;
    application::user_registration_contract!(run);
    application::session_persistence_contract!(run);
    application::code_persistence_contract!(run);
    application::user_deletion_contract!(run);
    application::clean_up_contract!(run);
}

mod trading_persistence {
    use super::*;
    application::trading_persistence_contract!(run);
}

mod account_provider {
    use super::*;
    application::account_provider_contract!(run);
    application::account_holdings_contract!(run);
}

mod instrument_provider {
    use super::*;
    application::instrument_contract!(run);
}

mod historical_provider {
    use super::*;
    application::historical_contract!(run);
}

mod live_provider {
    use super::*;
    application::live_contract!(run);
}

mod execution_provider {
    use super::*;
    application::execution_contract!(run);
    application::execution_failure_contract!(run);
}

mod stub_providers {
    use super::*;

    macro_rules! run_stub {
        ($suite:ident :: $case:ident) => {
            #[tokio::test]
            async fn $case() {
                let harness = UnavailableFakes::new(UnavailableReason::NotImplemented);
                contracts::in_time(contracts::$suite::$case(&harness)).await;
            }
        };
    }
    application::unavailable_contract!(run_stub);
}

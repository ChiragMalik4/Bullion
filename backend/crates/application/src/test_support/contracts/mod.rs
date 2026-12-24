//! What every adapter must do, whatever technology it uses.
//!
//! A suite is a list of cases. Each case is a public async function that takes the
//! adapter's harness and panics if a promise is broken. The macro named after a suite
//! passes every case to a macro of the caller, which turns it into a test with whatever
//! attribute the adapter needs:
//!
//! ```ignore
//! macro_rules! run {
//!     ($suite:ident :: $case:ident) => {
//!         #[tokio::test]
//!         async fn $case() {
//!             let harness = harness().await;
//!             contracts::in_time(contracts::$suite::$case(&harness)).await;
//!         }
//!     };
//! }
//! application::account_persistence_contract!(run);
//! ```
//!
//! | Suite | Harness | Needs |
//! |---|---|---|
//! | `account_persistence_contract` | [`PersistenceHarness`] | Accounts, portfolios, ledger |
//! | `trading_persistence_contract` | [`TradingHarness`] | Also orders, trades, holdings |
//!
//! [`in_time`] makes a case fail that would otherwise wait forever for a broken adapter.
//!
//! The cases provoke failures only in ways that every adapter can reproduce. They expect
//! an empty or separate database for each harness.

use std::time::Duration;

pub(crate) mod persistence;

pub use persistence::{
    PersistenceHarness, TradingHarness, accounts, idempotency, locking, trading,
};

/// How long one case may take. A case needs far less, also with a real database.
const CASE_LIMIT: Duration = Duration::from_secs(30);

/// Runs a case, and fails it if it does not finish.
pub async fn in_time(case: impl Future<Output = ()>) {
    let finished = tokio::time::timeout(CASE_LIMIT, case).await;
    finished.expect("the case did not finish: the adapter waits forever");
}

#[macro_export]
macro_rules! account_persistence_contract {
    ($run:ident) => {
        $run!(accounts::a_registration_is_stored_as_a_whole);
        $run!(accounts::an_unfinished_registration_stores_nothing);
        $run!(accounts::a_failed_registration_cannot_be_committed);
        $run!(accounts::an_account_needs_a_user_and_a_user_has_one_account);
        $run!(accounts::parallel_registrations_of_a_user_store_one_account);
        $run!(accounts::changes_are_visible_only_after_the_commit);
        $run!(accounts::a_rollback_or_a_drop_stores_nothing);
        $run!(accounts::a_cancelled_or_panicking_task_stores_nothing);
        $run!(accounts::every_failed_operation_prevents_the_commit);
        $run!(accounts::a_portfolio_changes_only_from_the_expected_version);
        $run!(accounts::an_account_has_one_active_portfolio);
        $run!(accounts::an_archived_portfolio_never_changes);
        $run!(accounts::the_ledger_adds_up_and_refuses_duplicates);
        $run!(accounts::other_accounts_are_invisible_and_not_writable);
        $run!(locking::a_transaction_belongs_to_the_locked_account);
        $run!(locking::an_unknown_account_cannot_be_locked);
        $run!(locking::an_uncommitted_account_cannot_be_locked);
        $run!(locking::waiting_too_long_reports_a_busy_account);
        $run!(locking::every_ending_releases_the_lock);
        $run!(locking::a_waiting_transaction_sees_the_commit_it_waited_for);
        $run!(locking::an_abandoned_wait_leaves_no_lock);
        $run!(locking::accounts_do_not_block_each_other);
        $run!(locking::plain_reads_do_not_wait);
        $run!(locking::parallel_changes_are_never_lost);
        $run!(locking::parallel_spending_never_overdraws);
    };
}

#[macro_export]
macro_rules! trading_persistence_contract {
    ($run:ident) => {
        $run!(trading::a_commit_stores_every_record_of_a_purchase);
        $run!(trading::a_purchase_stopped_at_any_step_leaves_nothing);
        $run!(trading::every_failed_order_operation_prevents_the_commit);
        $run!(trading::a_rejected_order_is_stored_without_a_trade);
        $run!(trading::a_finished_order_never_changes);
        $run!(trading::an_order_needs_its_portfolio_and_listing);
        $run!(trading::a_trade_fits_its_order_and_listing);
        $run!(trading::a_ledger_entry_needs_its_trade);
        $run!(trading::sales_are_found_by_portfolio_security_and_time);
        $run!(trading::a_sold_holding_is_kept_but_not_open);
        $run!(trading::a_closing_price_is_set_once_and_only_if_shares_are_held);
        $run!(trading::nothing_in_an_archived_portfolio_changes);
        $run!(trading::other_accounts_records_are_invisible_and_not_writable);
        $run!(trading::parallel_purchases_never_overdraw);
        $run!(idempotency::a_waiting_duplicate_finds_the_committed_order);
        $run!(idempotency::a_waiting_duplicate_finds_nothing_after_a_rollback);
        $run!(idempotency::parallel_duplicates_store_one_order);
        $run!(idempotency::a_key_is_used_once_per_account);
        $run!(idempotency::a_key_is_remembered_after_a_reset);
    };
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[tokio::test(start_paused = true)]
    #[should_panic(expected = "the case did not finish")]
    async fn a_case_that_waits_forever_fails() {
        super::in_time(std::future::pending()).await;
    }

    /// A case that is missing from its list would never run.
    #[test]
    fn every_case_is_listed() {
        let mut listed = BTreeSet::new();
        macro_rules! list {
            ($suite:ident :: $case:ident) => {
                assert!(listed.insert((stringify!($suite), stringify!($case))));
            };
        }
        crate::account_persistence_contract!(list);
        crate::trading_persistence_contract!(list);

        let sources = [
            ("accounts", include_str!("persistence/accounts.rs")),
            ("locking", include_str!("persistence/locking.rs")),
            ("trading", include_str!("persistence/trading.rs")),
            ("idempotency", include_str!("persistence/idempotency.rs")),
        ];
        let written: BTreeSet<_> = sources
            .into_iter()
            .flat_map(|(suite, source)| {
                let names = source.split("\npub async fn ").skip(1);
                names.map(move |rest| (suite, rest.split(['(', '<']).next().unwrap()))
            })
            .collect();
        assert_eq!(written, listed);
    }
}

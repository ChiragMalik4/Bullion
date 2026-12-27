//! The cases of the contract suites that no adapter of this crate can pass yet: orders,
//! trades, holdings and the reset get their tables in Phase 7. Until then the adapters
//! refuse these operations, and only the fakes run the cases.

/// Gives a case to `$run`, or to `$skip` if it waits for Phase 7. A case that is not named
/// here runs, so a new one cannot be forgotten.
macro_rules! unless_postponed {
    // The account provider: checks and resets also need holdings.
    ($run:ident, $skip:ident, account::a_reset_archives_the_portfolio_and_opens_another) => {
        $skip!(account::a_reset_archives_the_portfolio_and_opens_another);
    };
    ($run:ident, $skip:ident, account::a_repeated_reset_changes_nothing) => {
        $skip!(account::a_repeated_reset_changes_nothing);
    };
    ($run:ident, $skip:ident, account::a_reset_is_not_committed_by_the_provider) => {
        $skip!(account::a_reset_is_not_committed_by_the_provider);
    };
    ($run:ident, $skip:ident, account::a_check_compares_the_locked_cash) => {
        $skip!(account::a_check_compares_the_locked_cash);
    };
    ($run:ident, $skip:ident, account::a_check_reserves_nothing) => {
        $skip!(account::a_check_reserves_nothing);
    };
    ($run:ident, $skip:ident, account::a_check_needs_the_active_portfolio_of_the_account) => {
        $skip!(account::a_check_needs_the_active_portfolio_of_the_account);
    };
    // Holdings.
    ($run:ident, $skip:ident, holdings::a_sale_needs_enough_shares) => {
        $skip!(holdings::a_sale_needs_enough_shares);
    };
    ($run:ident, $skip:ident, holdings::a_sale_may_not_leave_negative_cash) => {
        $skip!(holdings::a_sale_may_not_leave_negative_cash);
    };
    ($run:ident, $skip:ident, holdings::a_reset_values_every_open_holding) => {
        $skip!(holdings::a_reset_values_every_open_holding);
    };
    ($run:ident, $skip:ident, holdings::a_reset_without_every_price_is_refused) => {
        $skip!(holdings::a_reset_without_every_price_is_refused);
    };
    // Orders, trades and holdings in the storage.
    ($run:ident, $skip:ident, trading::a_commit_stores_every_record_of_a_purchase) => {
        $skip!(trading::a_commit_stores_every_record_of_a_purchase);
    };
    ($run:ident, $skip:ident, trading::a_purchase_stopped_at_any_step_leaves_nothing) => {
        $skip!(trading::a_purchase_stopped_at_any_step_leaves_nothing);
    };
    ($run:ident, $skip:ident, trading::every_failed_order_operation_prevents_the_commit) => {
        $skip!(trading::every_failed_order_operation_prevents_the_commit);
    };
    ($run:ident, $skip:ident, trading::a_rejected_order_is_stored_without_a_trade) => {
        $skip!(trading::a_rejected_order_is_stored_without_a_trade);
    };
    ($run:ident, $skip:ident, trading::a_finished_order_never_changes) => {
        $skip!(trading::a_finished_order_never_changes);
    };
    ($run:ident, $skip:ident, trading::an_order_needs_its_portfolio_and_listing) => {
        $skip!(trading::an_order_needs_its_portfolio_and_listing);
    };
    ($run:ident, $skip:ident, trading::a_trade_fits_its_order_and_listing) => {
        $skip!(trading::a_trade_fits_its_order_and_listing);
    };
    ($run:ident, $skip:ident, trading::a_ledger_entry_needs_its_trade) => {
        $skip!(trading::a_ledger_entry_needs_its_trade);
    };
    ($run:ident, $skip:ident, trading::sales_are_found_by_portfolio_security_and_time) => {
        $skip!(trading::sales_are_found_by_portfolio_security_and_time);
    };
    ($run:ident, $skip:ident, trading::a_sold_holding_is_kept_but_not_open) => {
        $skip!(trading::a_sold_holding_is_kept_but_not_open);
    };
    ($run:ident, $skip:ident, trading::a_closing_price_is_set_once_and_only_if_shares_are_held) => {
        $skip!(trading::a_closing_price_is_set_once_and_only_if_shares_are_held);
    };
    ($run:ident, $skip:ident, trading::nothing_in_an_archived_portfolio_changes) => {
        $skip!(trading::nothing_in_an_archived_portfolio_changes);
    };
    ($run:ident, $skip:ident, trading::other_accounts_records_are_invisible_and_not_writable) => {
        $skip!(trading::other_accounts_records_are_invisible_and_not_writable);
    };
    ($run:ident, $skip:ident, trading::parallel_purchases_never_overdraw) => {
        $skip!(trading::parallel_purchases_never_overdraw);
    };
    ($run:ident, $skip:ident, idempotency::a_waiting_duplicate_finds_the_committed_order) => {
        $skip!(idempotency::a_waiting_duplicate_finds_the_committed_order);
    };
    ($run:ident, $skip:ident, idempotency::a_waiting_duplicate_finds_nothing_after_a_rollback) => {
        $skip!(idempotency::a_waiting_duplicate_finds_nothing_after_a_rollback);
    };
    ($run:ident, $skip:ident, idempotency::parallel_duplicates_store_one_order) => {
        $skip!(idempotency::parallel_duplicates_store_one_order);
    };
    ($run:ident, $skip:ident, idempotency::a_key_is_used_once_per_account) => {
        $skip!(idempotency::a_key_is_used_once_per_account);
    };
    ($run:ident, $skip:ident, idempotency::a_key_is_remembered_after_a_reset) => {
        $skip!(idempotency::a_key_is_remembered_after_a_reset);
    };
    ($run:ident, $skip:ident, $suite:ident :: $case:ident) => {
        $run!($suite::$case);
    };
}

/// Does nothing with a postponed case.
macro_rules! skip {
    ($suite:ident :: $case:ident) => {};
}

pub(crate) use {skip, unless_postponed};

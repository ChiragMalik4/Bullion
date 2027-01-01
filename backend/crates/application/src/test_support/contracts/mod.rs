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
//! | `user_registration_contract` | [`UserHarness`] | Users and what is created with them |
//! | `session_persistence_contract` | [`SessionHarness`] | Sessions and their refresh tokens |
//! | `code_persistence_contract` | [`CodeHarness`] | Codes sent by email |
//! | `user_deletion_contract` | [`DeletionHarness`] | Users with everything that belongs to them |
//! | `clean_up_contract` | [`CleanUpHarness`] | The same, and records that have become old |
//! | `trading_persistence_contract` | [`TradingHarness`] | Also orders, trades, holdings |
//! | `account_provider_contract` | [`AccountProviderHarness`] | Accounts, portfolios, ledger |
//! | `account_holdings_contract` | [`AccountProviderHarness`] + [`TradingHarness`] | Also holdings |
//! | `instrument_contract` | [`InstrumentHarness`] | |
//! | `historical_contract` | [`HistoricalHarness`] | |
//! | `live_contract` | [`LiveHarness`] | |
//! | `execution_contract` | [`ExecutionHarness`] | |
//! | `execution_failure_contract` | [`FailingExecutionHarness`] | A provider that can lose an answer |
//! | `security_contract` | [`SecurityPorts`] | Passwords, tokens, secrets and codes |
//! | `background_contract` | `Background` | Tasks that outlive their request |
//! | `unavailable_contract` | [`UnavailableHarness`] | Providers that do not work, such as stubs |
//!
//! [`in_time`] makes a case fail that would otherwise wait forever for a broken adapter.
//!
//! The cases provoke failures only in ways that every adapter can reproduce. They expect
//! an empty or separate database for each harness.

use std::time::Duration;

pub mod background;
pub(crate) mod persistence;
mod providers;
pub mod security;

pub use persistence::{
    PersistenceHarness, TradingHarness, accounts,
    cleanup::{self, CleanUpHarness},
    codes::{self, CodeHarness, StoredCode, StoredCodes},
    deletion::{self, DeletionHarness, StoredEntry},
    idempotency, locking,
    sessions::{self, SessionHarness, StoredSession, StoredToken},
    trading,
    users::{self, StoredUser, UserHarness},
};
pub use providers::{
    AccountProviderHarness, ExecutionHarness, FailingExecutionHarness, HistoricalHarness,
    InstrumentHarness, LiveHarness, UnavailableHarness, account, execution, historical, holdings,
    instrument, live, unavailable,
};

pub use security::SecurityPorts;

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
        $run!(accounts::a_portfolio_keeps_its_capital_and_creation_time);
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
macro_rules! user_registration_contract {
    ($run:ident) => {
        $run!(users::a_user_is_stored_with_every_record);
        $run!(users::an_unfinished_user_leaves_nothing);
        $run!(users::a_failure_after_the_user_stores_nothing);
        $run!(users::an_address_is_used_once_in_whatever_case);
        $run!(users::a_transaction_creates_one_user_and_only_their_account);
        $run!(users::an_unknown_user_has_no_profile);
        $run!(users::parallel_registrations_of_an_address_store_one_user);
        $run!(users::an_address_is_free_again_after_a_rollback);
    };
}

#[macro_export]
macro_rules! session_persistence_contract {
    ($run:ident) => {
        $run!(sessions::a_login_stores_a_session_with_its_token);
        $run!(sessions::a_user_is_found_by_their_address_in_whatever_case);
        $run!(sessions::a_user_is_found_by_their_own_id);
        $run!(sessions::a_refresh_exchanges_the_token);
        $run!(sessions::an_unfinished_refresh_changes_nothing);
        $run!(sessions::a_token_is_exchanged_only_once);
        $run!(sessions::a_reuse_ends_the_session_for_good);
        $run!(sessions::an_unknown_token_locks_nothing);
        $run!(sessions::signing_out_ends_one_session_once);
        $run!(sessions::a_live_session_ends_others_of_its_user);
        $run!(sessions::the_list_has_the_live_sessions_newest_first);
        $run!(sessions::a_listed_session_shows_its_times_and_label);
        $run!(sessions::only_a_live_session_may_ask_for_the_list);
        $run!(sessions::a_waiting_refresh_sees_what_it_waited_for);
        $run!(sessions::waiting_too_long_for_a_session_changes_nothing);
        $run!(sessions::of_parallel_refreshes_one_succeeds_and_the_session_ends);
        $run!(sessions::of_two_sessions_ending_each_other_one_wins);
    };
}

/// For a runtime whose time is paused.
#[macro_export]
macro_rules! background_contract {
    ($run:ident) => {
        $run!(background::an_email_follows_only_a_confirmed_commit);
        $run!(background::work_without_a_result_follows_the_same_rule);
        $run!(background::a_place_that_is_not_used_is_free_again);
        $run!(background::a_task_goes_on_when_nobody_waits_for_it);
        $run!(background::a_commit_never_waits_for_an_email);
        $run!(background::preparing_and_sending_share_the_turns);
        $run!(background::sending_has_a_limit_and_is_not_repeated);
    };
}

#[macro_export]
macro_rules! code_persistence_contract {
    ($run:ident) => {
        $run!(codes::the_first_code_is_stored_with_the_registration);
        $run!(codes::another_code_ends_the_one_before_and_keeps_the_attempts);
        $run!(codes::each_purpose_has_its_own_codes_and_attempts);
        $run!(codes::a_right_code_verifies_the_address_once);
        $run!(codes::a_reset_replaces_the_password_and_ends_every_session);
        $run!(codes::without_an_active_code_nothing_changes);
        $run!(codes::an_unfinished_change_of_a_user_stores_nothing);
        $run!(codes::an_unknown_user_or_address_locks_nothing);
        $run!(codes::only_the_latest_attempts_and_emails_are_read);
        $run!(codes::a_waiting_transaction_sees_the_codes_it_waited_for);
        $run!(codes::waiting_too_long_for_a_user_changes_nothing);
        $run!(codes::parallel_guesses_never_exceed_the_limit);
        $run!(codes::a_login_that_waited_for_a_reset_stores_nothing);
        $run!(codes::a_login_that_waited_for_an_unfinished_reset_goes_on);
    };
}

#[macro_export]
macro_rules! user_deletion_contract {
    ($run:ident) => {
        $run!(deletion::a_deleted_user_is_gone_with_everything);
        $run!(deletion::other_users_keep_everything);
        $run!(deletion::entries_stay_without_the_user);
        $run!(deletion::only_a_matching_user_session_and_hash_delete);
        $run!(deletion::the_first_check_that_fails_decides);
        $run!(deletion::a_lock_delays_only_the_checks_behind_it);
        $run!(deletion::a_user_without_an_account_is_not_deleted);
        $run!(deletion::an_entry_id_in_use_deletes_nothing);
        $run!(deletion::a_second_deletion_finds_nobody);
        $run!(deletion::of_parallel_deletions_one_succeeds);
        $run!(deletion::a_deletion_sees_what_it_waited_for);
        $run!(deletion::waiting_too_long_deletes_nothing);
        $run!(deletion::the_address_is_free_afterwards);
    };
}

#[macro_export]
macro_rules! clean_up_contract {
    ($run:ident) => {
        $run!(cleanup::each_kind_removes_its_own_old_records);
        $run!(cleanup::what_is_not_old_enough_stays);
        $run!(cleanup::a_session_waits_for_its_used_tokens);
        $run!(cleanup::the_entry_of_a_removed_session_stays_with_its_user);
        $run!(cleanup::a_user_can_be_deleted_after_a_clean_up);
        $run!(cleanup::a_batch_is_limited_and_begins_with_the_oldest);
        $run!(cleanup::a_locked_session_is_left_without_waiting);
        $run!(cleanup::without_old_records_nothing_changes);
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

#[macro_export]
macro_rules! account_provider_contract {
    ($run:ident) => {
        $run!(account::capabilities_describe_a_paper_account);
        $run!(account::opening_stores_a_funded_portfolio_once_committed);
        $run!(account::a_failed_opening_leaves_nothing);
        $run!(account::a_reset_archives_the_portfolio_and_opens_another);
        $run!(account::a_repeated_reset_changes_nothing);
        $run!(account::a_reset_is_not_committed_by_the_provider);
        $run!(account::locks_are_exclusive_and_owned_by_the_caller);
        $run!(account::a_check_compares_the_locked_cash);
        $run!(account::a_check_reserves_nothing);
        $run!(account::a_check_needs_the_active_portfolio_of_the_account);
        $run!(account::queries_need_a_portfolio_of_the_account);
    };
}

#[macro_export]
macro_rules! account_holdings_contract {
    ($run:ident) => {
        $run!(holdings::a_sale_needs_enough_shares);
        $run!(holdings::a_sale_may_not_leave_negative_cash);
        $run!(holdings::a_reset_values_every_open_holding);
        $run!(holdings::a_reset_without_every_price_is_refused);
    };
}

#[macro_export]
macro_rules! instrument_contract {
    ($run:ident) => {
        $run!(instrument::the_catalogue_matches_the_capabilities);
        $run!(instrument::fetching_again_gives_the_same_records);
    };
}

#[macro_export]
macro_rules! historical_contract {
    ($run:ident) => {
        $run!(historical::candles_match_the_request_and_the_data_kind);
        $run!(historical::the_range_excludes_its_end);
        $run!(historical::a_range_without_candles_is_empty);
        $run!(historical::unsupported_intervals_are_refused);
        $run!(historical::an_unknown_instrument_is_not_found);
    };
}

#[macro_export]
macro_rules! live_contract {
    ($run:ident) => {
        $run!(live::a_stream_carries_only_what_was_requested);
        $run!(live::events_match_the_declared_data_kind);
        $run!(live::dropping_a_stream_ends_its_subscription_only);
        $run!(live::a_lost_feed_ends_the_stream);
        $run!(live::snapshots_match_the_capabilities);
        $run!(live::an_unknown_instrument_is_not_found);
    };
}

#[macro_export]
macro_rules! execution_contract {
    ($run:ident) => {
        $run!(execution::a_fill_covers_the_order_at_the_supplied_quote_and_time);
        $run!(execution::a_quote_without_bid_and_ask_is_a_rejection);
    };
}

#[macro_export]
macro_rules! execution_failure_contract {
    ($run:ident) => {
        $run!(execution::a_lost_answer_is_never_reported_as_a_result);
        $run!(execution::a_definite_failure_is_reported_as_not_executed);
    };
}

#[macro_export]
macro_rules! security_contract {
    ($run:ident) => {
        $run!(security::a_password_matches_only_its_own_hash);
        $run!(security::equal_passwords_have_different_hashes);
        $run!(security::an_unknown_user_never_matches);
        $run!(security::an_unreadable_hash_is_an_error);
        $run!(security::a_token_returns_its_claims);
        $run!(security::a_token_expires_on_the_second);
        $run!(security::an_altered_token_is_not_valid);
        $run!(security::a_code_works_only_for_its_user_and_purpose);
        $run!(security::a_missing_code_never_matches);
        $run!(security::secrets_do_not_repeat);
        $run!(security::a_refresh_token_is_found_by_its_hash);
    };
}

#[macro_export]
macro_rules! unavailable_contract {
    ($run:ident) => {
        $run!(unavailable::the_instrument_provider_refuses);
        $run!(unavailable::the_historical_provider_refuses);
        $run!(unavailable::the_live_provider_refuses);
        $run!(unavailable::the_execution_provider_refuses);
        $run!(unavailable::the_account_provider_refuses);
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
        crate::user_registration_contract!(list);
        crate::session_persistence_contract!(list);
        crate::code_persistence_contract!(list);
        crate::user_deletion_contract!(list);
        crate::clean_up_contract!(list);
        crate::trading_persistence_contract!(list);
        crate::account_provider_contract!(list);
        crate::account_holdings_contract!(list);
        crate::instrument_contract!(list);
        crate::historical_contract!(list);
        crate::live_contract!(list);
        crate::execution_contract!(list);
        crate::execution_failure_contract!(list);
        crate::security_contract!(list);
        crate::unavailable_contract!(list);
        crate::background_contract!(list);

        let sources = [
            ("accounts", include_str!("persistence/accounts.rs")),
            ("users", include_str!("persistence/users.rs")),
            ("sessions", include_str!("persistence/sessions.rs")),
            ("codes", include_str!("persistence/codes.rs")),
            ("deletion", include_str!("persistence/deletion.rs")),
            ("cleanup", include_str!("persistence/cleanup.rs")),
            ("locking", include_str!("persistence/locking.rs")),
            ("trading", include_str!("persistence/trading.rs")),
            ("idempotency", include_str!("persistence/idempotency.rs")),
            ("account", include_str!("providers/account.rs")),
            ("holdings", include_str!("providers/holdings.rs")),
            ("instrument", include_str!("providers/instrument.rs")),
            ("historical", include_str!("providers/historical.rs")),
            ("live", include_str!("providers/live.rs")),
            ("execution", include_str!("providers/execution.rs")),
            ("security", include_str!("security.rs")),
            ("unavailable", include_str!("providers/unavailable.rs")),
            ("background", include_str!("background.rs")),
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

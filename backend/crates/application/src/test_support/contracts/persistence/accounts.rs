//! Registration, endings of a transaction, portfolios and the ledger.

use domain::{Balances, Money, Portfolio, PortfolioData, PortfolioId, UserId};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::sleep;

use super::{
    DUPLICATE, MISSING, NOT_FOUND, NOT_WRITABLE, PersistenceHarness, WRONG_ACCOUNT, manage,
    register, replace_portfolio, stored_portfolio,
};
use crate::ports::{AccountError, CommitError, NewAccount, RepositoryError};
use crate::test_support::samples::{Samples, archived, at, spend};

const CAPITAL: i64 = 100_000;

async fn is_registered(h: &impl PersistenceHarness, account: NewAccount) -> bool {
    match h.persistence().begin_for_management(account.id).await {
        Ok(tx) => {
            tx.rollback().await.unwrap();
            true
        }
        Err(AccountError::NotFound) => false,
        Err(error) => panic!("unexpected error: {error}"),
    }
}

pub async fn a_registration_is_stored_as_a_whole(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, portfolio) = register(h, &samples, CAPITAL).await;
    let id = portfolio.data().id;

    let mut tx = manage(&*h.persistence(), account.id).await;
    let store = tx.store();
    assert_eq!(store.active_portfolio().await, Ok(Some(portfolio)));
    assert_eq!(store.find_portfolio(id).await, Ok(Some(portfolio)));
    let balance = store.ledger().balance(id).await;
    assert_eq!(balance, Ok(Money::from_paise(CAPITAL)));
    let balances = h.persistence().read_balances(account.id, id).await;
    assert_eq!(balances, Ok(portfolio.data().balances));
}

pub async fn an_unfinished_registration_stores_nothing(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    for drop_it in [true, false] {
        let account = samples.account();
        h.prepare_user(account.user_id).await;
        let portfolio = samples.portfolio(account.id, CAPITAL);
        let mut tx = h.registration().begin().await.unwrap();
        let store = tx.new_account().insert_account(account).await.unwrap();
        store.portfolios().insert(&portfolio).await.unwrap();
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        assert!(!is_registered(h, account).await);

        // Nothing is left behind that would stop another attempt.
        let mut tx = h.registration().begin().await.unwrap();
        assert!(tx.new_account().insert_account(account).await.is_ok());
        tx.commit().await.unwrap();
        assert!(is_registered(h, account).await);
    }
}

pub async fn a_failed_registration_cannot_be_committed(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let portfolio = samples.portfolio(account.id, CAPITAL);
    let mut tx = h.registration().begin().await.unwrap();
    let store = tx.new_account().insert_account(account).await.unwrap();
    store.portfolios().insert(&portfolio).await.unwrap();
    assert_eq!(store.portfolios().insert(&portfolio).await, DUPLICATE);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert!(!is_registered(h, account).await);
}

pub async fn an_account_needs_a_user_and_a_user_has_one_account(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (existing, _) = register(h, &samples, CAPITAL).await;
    let unknown_user = samples.account();
    let same_user = NewAccount {
        user_id: existing.user_id,
        ..samples.account()
    };
    for (account, expected) in [
        (unknown_user, RepositoryError::MissingReference),
        (same_user, RepositoryError::Duplicate),
    ] {
        let mut tx = h.registration().begin().await.unwrap();
        let inserted = tx.new_account().insert_account(account).await;
        assert_eq!(inserted.err(), Some(expected));
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        assert!(!is_registered(h, account).await);
    }
}

pub async fn parallel_registrations_of_a_user_store_one_account(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let user_id = samples.id(UserId::from_uuid);
    h.prepare_user(user_id).await;
    let mut tasks = JoinSet::new();
    for _ in 0..8 {
        let account = NewAccount {
            user_id,
            ..samples.account()
        };
        let registration = h.registration();
        let overlap = h.lock_limit() / 10;
        tasks.spawn(async move {
            let mut tx = registration.begin().await.unwrap();
            let inserted = tx.new_account().insert_account(account).await;
            match inserted.err() {
                None => {
                    // Lets the others try while this one is not committed.
                    sleep(overlap).await;
                    tx.commit().await.unwrap();
                    Some(account)
                }
                Some(RepositoryError::Duplicate) => None,
                Some(error) => panic!("unexpected error: {error}"),
            }
        });
    }
    let results = tasks.join_all().await;
    let stored: Vec<_> = results.into_iter().flatten().collect();
    assert_eq!(stored.len(), 1);
    assert!(is_registered(h, stored[0]).await);
}

pub async fn changes_are_visible_only_after_the_commit(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, before) = register(h, &samples, CAPITAL).await;
    let id = before.data().id;
    let after = spend(&before, 1);
    let persistence = h.persistence();
    let visible = || persistence.read_balances(account.id, id);

    let mut tx = manage(&*persistence, account.id).await;
    tx.store().portfolios().save(&after, 1).await.unwrap();
    let own_view = tx.store().find_portfolio(id).await;
    assert_eq!(own_view, Ok(Some(after)), "a transaction sees its changes");
    assert_eq!(visible().await, Ok(before.data().balances));
    tx.commit().await.unwrap();
    assert_eq!(visible().await, Ok(after.data().balances));
    assert_eq!(stored_portfolio(h, account.id, id).await, Some(after));
}

pub async fn a_rollback_or_a_drop_stores_nothing(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, before) = register(h, &samples, CAPITAL).await;
    for drop_it in [true, false] {
        let mut tx = manage(&*h.persistence(), account.id).await;
        let changed = spend(&before, 1);
        tx.store().portfolios().save(&changed, 1).await.unwrap();
        if drop_it {
            drop(tx);
        } else {
            tx.rollback().await.unwrap();
        }
        let stored = stored_portfolio(h, account.id, before.data().id).await;
        assert_eq!(stored, Some(before));
    }
}

pub async fn a_cancelled_or_panicking_task_stores_nothing(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, before) = register(h, &samples, CAPITAL).await;
    for panics in [true, false] {
        let persistence = h.persistence();
        let changed = spend(&before, 1);
        let (written, was_written) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut tx = manage(&*persistence, account.id).await;
            tx.store().portfolios().save(&changed, 1).await.unwrap();
            written.send(()).unwrap();
            assert!(!panics, "this panic is part of the test");
            std::future::pending::<()>().await;
            tx.commit().await.unwrap();
        });
        was_written.await.unwrap();
        if !panics {
            task.abort();
        }
        assert_eq!(task.await.unwrap_err().is_panic(), panics);
        let stored = stored_portfolio(h, account.id, before.data().id).await;
        assert_eq!(stored, Some(before));
    }
}

/// Every error that the account tables can cause, each ignored by the caller.
pub async fn every_failed_operation_prevents_the_commit(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, first) = register(h, &samples, CAPITAL).await;
    let (_, foreign) = register(h, &samples, CAPITAL).await;
    let active = replace_portfolio(h, &samples, &first).await;
    let unknown = samples.portfolio(account.id, CAPITAL);
    for expected in [
        RepositoryError::Duplicate,
        RepositoryError::NotFound,
        RepositoryError::MissingReference,
        RepositoryError::NotWritable,
        RepositoryError::VersionConflict,
        RepositoryError::WrongAccount,
    ] {
        let mut tx = manage(&*h.persistence(), account.id).await;
        let store = tx.store();
        let changed = spend(&active, 1);
        store.portfolios().save(&changed, 1).await.unwrap();
        let failed = match expected {
            RepositoryError::Duplicate => store.portfolios().insert(&active).await,
            RepositoryError::NotFound => store.portfolios().save(&unknown, 1).await,
            RepositoryError::MissingReference => {
                let entry = samples.initial_credit(&unknown);
                store.ledger().append(&[entry]).await
            }
            RepositoryError::NotWritable => store.portfolios().save(&archived(&first), 2).await,
            RepositoryError::VersionConflict => {
                store.portfolios().save(&spend(&changed, 1), 1).await
            }
            _ => store.portfolios().save(&foreign, 1).await,
        };
        assert_eq!(failed, Err(expected));
        // A later success, if the adapter still allows one, does not repair anything.
        let _ = store.portfolios().save(&spend(&changed, 1), 2).await;
        assert_eq!(
            tx.commit().await,
            Err(CommitError::RolledBack),
            "{expected}"
        );
        let stored = stored_portfolio(h, account.id, active.data().id).await;
        assert_eq!(stored, Some(active), "{expected}");
    }
}

pub async fn a_portfolio_changes_only_from_the_expected_version(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, first) = register(h, &samples, CAPITAL).await;
    let second = spend(&first, 1);
    let mut tx = manage(&*h.persistence(), account.id).await;
    tx.store().portfolios().save(&second, 1).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = manage(&*h.persistence(), account.id).await;
    let outdated = tx.store().portfolios().save(&spend(&first, 2), 1).await;
    assert_eq!(outdated, Err(RepositoryError::VersionConflict));
    drop(tx);
    let stored = stored_portfolio(h, account.id, first.data().id).await;
    assert_eq!(stored, Some(second));
}

/// Both belong to the initial credit, which never changes either.
pub async fn a_portfolio_keeps_its_capital_and_creation_time(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, first) = register(h, &samples, CAPITAL).await;
    let next = *spend(&first, 1).data();
    for changed in [
        PortfolioData {
            initial_capital: Money::from_paise(CAPITAL + 1),
            ..next
        },
        PortfolioData {
            created_at: at(1),
            ..next
        },
    ] {
        let changed = Portfolio::new(changed).unwrap();
        let mut tx = manage(&*h.persistence(), account.id).await;
        let saved = tx.store().portfolios().save(&changed, 1).await;
        assert_eq!(saved, NOT_WRITABLE);
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    }
    let stored = stored_portfolio(h, account.id, first.data().id).await;
    assert_eq!(stored, Some(first));
}

pub async fn an_account_has_one_active_portfolio(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, first) = register(h, &samples, CAPITAL).await;
    let second = samples.portfolio(account.id, CAPITAL);
    let mut tx = manage(&*h.persistence(), account.id).await;
    assert_eq!(tx.store().portfolios().insert(&second).await, DUPLICATE);
    drop(tx);

    let second = replace_portfolio(h, &samples, &first).await;
    let mut tx = manage(&*h.persistence(), account.id).await;
    let store = tx.store();
    assert_eq!(store.active_portfolio().await, Ok(Some(second)));
    let old = store.find_portfolio(first.data().id).await;
    assert_eq!(old, Ok(Some(archived(&first))), "it stays readable");
}

pub async fn an_archived_portfolio_never_changes(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, first) = register(h, &samples, CAPITAL).await;
    replace_portfolio(h, &samples, &first).await;
    let old = archived(&first);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let saved = tx.store().portfolios().save(&spend(&old, 1), 2).await;
    assert_eq!(saved, NOT_WRITABLE);
    drop(tx);
    let mut tx = manage(&*h.persistence(), account.id).await;
    let entry = samples.initial_credit(&first);
    assert_eq!(tx.store().ledger().append(&[entry]).await, NOT_WRITABLE);
    drop(tx);
    let stored = stored_portfolio(h, account.id, first.data().id).await;
    assert_eq!(stored, Some(old));
}

pub async fn the_ledger_adds_up_and_refuses_duplicates(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, portfolio) = register(h, &samples, CAPITAL).await;
    let id = portfolio.data().id;

    // The capital is credited once, also if the second entry has an ID of its own.
    let again = samples.initial_credit(&portfolio);
    let mut tx = manage(&*h.persistence(), account.id).await;
    assert_eq!(tx.store().ledger().append(&[again]).await, DUPLICATE);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));

    // Each portfolio has its own sum.
    let next = replace_portfolio(h, &samples, &portfolio).await;
    let credit = samples.initial_credit(&next);
    let mut tx = manage(&*h.persistence(), account.id).await;
    let empty = tx.store().ledger().balance(next.data().id).await;
    assert_eq!(empty, Ok(Money::ZERO));
    tx.store().ledger().append(&[credit]).await.unwrap();
    tx.commit().await.unwrap();

    let mut tx = manage(&*h.persistence(), account.id).await;
    for id in [id, next.data().id] {
        let balance = tx.store().ledger().balance(id).await;
        assert_eq!(balance, Ok(Money::from_paise(CAPITAL)));
    }
    assert_eq!(tx.store().ledger().append(&[credit]).await, DUPLICATE);
    drop(tx);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let unknown = samples.id(PortfolioId::from_uuid);
    let missing = tx.store().ledger().balance(unknown).await;
    assert_eq!(missing.map(drop), NOT_FOUND);
    drop(tx);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let entry = samples.initial_credit(&samples.portfolio(account.id, CAPITAL));
    assert_eq!(tx.store().ledger().append(&[entry]).await, MISSING);
}

pub async fn other_accounts_are_invisible_and_not_writable(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, own) = register(h, &samples, CAPITAL).await;
    let (other_account, other) = register(h, &samples, CAPITAL).await;
    let id = other.data().id;

    let mut tx = manage(&*h.persistence(), account.id).await;
    let store = tx.store();
    assert_eq!(store.find_portfolio(id).await, Ok(None));
    assert_eq!(store.active_portfolio().await, Ok(Some(own)));
    let saved = store.portfolios().save(&spend(&other, 1), 1).await;
    assert_eq!(saved, WRONG_ACCOUNT);
    drop(tx);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let inserted = tx.store().portfolios();
    let foreign = samples.portfolio(other_account.id, CAPITAL);
    assert_eq!(inserted.insert(&foreign).await, WRONG_ACCOUNT);
    drop(tx);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let entry = samples.initial_credit(&other);
    assert_eq!(tx.store().ledger().append(&[entry]).await, WRONG_ACCOUNT);
    drop(tx);

    let mut tx = manage(&*h.persistence(), account.id).await;
    let balance = tx.store().ledger().balance(id).await;
    assert_eq!(balance.map(drop), NOT_FOUND);
    drop(tx);

    let not_found: Result<Balances, _> = Err(AccountError::NotFound);
    let mixed = h.persistence().read_balances(account.id, id).await;
    assert_eq!(mixed, not_found);
    let stored = stored_portfolio(h, other_account.id, id).await;
    assert_eq!(stored, Some(other));
}

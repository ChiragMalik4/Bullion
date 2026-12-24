//! The account lock.

use domain::{AccountId, Money};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout};

use super::{PersistenceHarness, manage, register, stored_portfolio};
use crate::ports::{AccountError, AccountPersistence};
use crate::test_support::samples::{Samples, spend};

const CAPITAL: i64 = 100_000;

/// Locks the account for an order or for management, and ends the transaction at once.
async fn try_lock(
    persistence: &dyn AccountPersistence,
    id: AccountId,
    for_order: bool,
) -> Result<(), AccountError> {
    if for_order {
        persistence.begin_for_order(id).await.map(drop)
    } else {
        persistence.begin_for_management(id).await.map(drop)
    }
}

pub async fn a_transaction_belongs_to_the_locked_account(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, _) = register(h, &samples, CAPITAL).await;
    register(h, &samples, CAPITAL).await;
    let tx = h.persistence().begin_for_order(account.id).await;
    assert_eq!(tx.unwrap().account_id(), account.id);
    let tx = manage(&*h.persistence(), account.id).await;
    assert_eq!(tx.account_id(), account.id);
}

pub async fn an_unknown_account_cannot_be_locked(h: &impl PersistenceHarness) {
    let id = Samples::default().account().id;
    for for_order in [true, false] {
        let locked = try_lock(&*h.persistence(), id, for_order).await;
        assert_eq!(locked, Err(AccountError::NotFound));
    }
}

pub async fn an_uncommitted_account_cannot_be_locked(h: &impl PersistenceHarness) {
    let account = Samples::default().account();
    h.prepare_user(account.user_id).await;
    let mut tx = h.registration().begin().await.unwrap();
    assert!(tx.new_account().insert_account(account).await.is_ok());
    let locked = try_lock(&*h.persistence(), account.id, true).await;
    assert_eq!(locked, Err(AccountError::NotFound));
    tx.commit().await.unwrap();
    assert_eq!(try_lock(&*h.persistence(), account.id, true).await, Ok(()));
}

/// Orders and account management use the same lock, in every combination.
pub async fn waiting_too_long_reports_a_busy_account(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, mut portfolio) = register(h, &samples, CAPITAL).await;
    let persistence = h.persistence();
    for for_order in [true, false] {
        let mut holder = manage(&*persistence, account.id).await;
        let started = Instant::now();
        let waited = try_lock(&*persistence, account.id, for_order);
        // Without a limit of its own the adapter would wait forever.
        let limit = h.lock_limit() * 5 + std::time::Duration::from_secs(5);
        let waited = timeout(limit, waited).await.expect("no lock timeout");
        assert_eq!(waited, Err(AccountError::AccountBusy));
        assert!(started.elapsed() >= h.lock_limit().mul_f32(0.9));

        // The holder is unaffected, and the account can be used afterwards.
        let next = spend(&portfolio, 1);
        let version = portfolio.data().version;
        let saved = holder.store().portfolios().save(&next, version).await;
        assert_eq!(saved, Ok(()));
        holder.commit().await.unwrap();
        portfolio = next;
        assert_eq!(try_lock(&*persistence, account.id, for_order).await, Ok(()));
    }
    let holder = persistence.begin_for_order(account.id).await.unwrap();
    let waited = try_lock(&*persistence, account.id, false).await;
    assert_eq!(waited, Err(AccountError::AccountBusy));
    drop(holder);
}

pub async fn every_ending_releases_the_lock(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, _) = register(h, &samples, CAPITAL).await;
    let persistence = h.persistence();
    let free = || try_lock(&*persistence, account.id, false);

    let order = || persistence.begin_for_order(account.id);
    order().await.unwrap().commit().await.unwrap();
    assert_eq!(free().await, Ok(()), "after a commit");
    order().await.unwrap().rollback().await.unwrap();
    assert_eq!(free().await, Ok(()), "after a rollback");
    drop(order().await.unwrap());
    assert_eq!(free().await, Ok(()), "after a drop");

    let management = || persistence.begin_for_management(account.id);
    management().await.unwrap().commit().await.unwrap();
    assert_eq!(free().await, Ok(()), "after a commit");
    management().await.unwrap().rollback().await.unwrap();
    assert_eq!(free().await, Ok(()), "after a rollback");
    drop(management().await.unwrap());
    assert_eq!(free().await, Ok(()), "after a drop");

    // A refused commit ends the transaction too.
    let mut tx = management().await.unwrap();
    let unknown = samples.portfolio(account.id, CAPITAL);
    assert!(tx.store().portfolios().save(&unknown, 1).await.is_err());
    assert!(tx.commit().await.is_err());
    assert_eq!(free().await, Ok(()), "after a refused commit");
}

pub async fn a_waiting_transaction_sees_the_commit_it_waited_for(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, before) = register(h, &samples, CAPITAL).await;
    let after = spend(&before, 1);
    let mut holder = manage(&*h.persistence(), account.id).await;
    let persistence = h.persistence();
    let waiting = tokio::spawn(async move {
        let mut tx = persistence.begin_for_management(account.id).await.unwrap();
        tx.store().active_portfolio().await.unwrap()
    });
    sleep(h.lock_limit() / 4).await;
    assert!(!waiting.is_finished(), "the lock was not exclusive");
    holder.store().portfolios().save(&after, 1).await.unwrap();
    holder.commit().await.unwrap();
    assert_eq!(waiting.await.unwrap(), Some(after));
}

pub async fn an_abandoned_wait_leaves_no_lock(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, _) = register(h, &samples, CAPITAL).await;
    let holder = manage(&*h.persistence(), account.id).await;
    let persistence = h.persistence();
    let waiting = tokio::spawn(async move { try_lock(&*persistence, account.id, true).await });
    sleep(h.lock_limit() / 4).await;
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());
    drop(holder);
    let locked = try_lock(&*h.persistence(), account.id, false).await;
    assert_eq!(locked, Ok(()));
}

pub async fn accounts_do_not_block_each_other(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (first, _) = register(h, &samples, CAPITAL).await;
    let (second, _) = register(h, &samples, CAPITAL).await;
    let _holder = manage(&*h.persistence(), first.id).await;
    let locked = try_lock(&*h.persistence(), second.id, true).await;
    assert_eq!(locked, Ok(()));
}

pub async fn plain_reads_do_not_wait(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, portfolio) = register(h, &samples, CAPITAL).await;
    let _holder = manage(&*h.persistence(), account.id).await;
    let persistence = h.persistence();
    let read = persistence.read_balances(account.id, portfolio.data().id);
    let read = timeout(h.lock_limit() * 5, read).await;
    assert_eq!(read, Ok(Ok(portfolio.data().balances)));
}

pub async fn parallel_changes_are_never_lost(h: &impl PersistenceHarness) {
    const TASKS: u64 = 50;
    let samples = Samples::default();
    let (account, portfolio) = register(h, &samples, CAPITAL).await;
    let mut tasks = JoinSet::new();
    for _ in 0..TASKS {
        let persistence = h.persistence();
        tasks.spawn(async move {
            let mut tx = manage(&*persistence, account.id).await;
            let current = tx.store().active_portfolio().await.unwrap().unwrap();
            // Gives others the chance to interfere between reading and writing.
            tokio::task::yield_now().await;
            let version = current.data().version;
            let next = spend(&current, 1);
            let portfolios = tx.store().portfolios();
            portfolios.save(&next, version).await.unwrap();
            tx.commit().await.unwrap();
        });
    }
    tasks.join_all().await;
    let stored = stored_portfolio(h, account.id, portfolio.data().id).await;
    let stored = *stored.unwrap().data();
    assert_eq!(stored.version, 1 + TASKS);
    assert_eq!(stored.balances.cash, Money::from_paise(CAPITAL - 50));
}

pub async fn parallel_spending_never_overdraws(h: &impl PersistenceHarness) {
    let samples = Samples::default();
    let (account, portfolio) = register(h, &samples, CAPITAL).await;
    let cost = CAPITAL / 10;
    let mut tasks = JoinSet::new();
    for _ in 0..50 {
        let persistence = h.persistence();
        tasks.spawn(async move {
            let mut tx = manage(&*persistence, account.id).await;
            let current = tx.store().active_portfolio().await.unwrap().unwrap();
            tokio::task::yield_now().await;
            if current.data().balances.cash < Money::from_paise(cost) {
                tx.rollback().await.unwrap();
                return 0;
            }
            let version = current.data().version;
            let next = spend(&current, cost);
            let portfolios = tx.store().portfolios();
            portfolios.save(&next, version).await.unwrap();
            tx.commit().await.unwrap();
            1
        });
    }
    let successful: u32 = tasks.join_all().await.into_iter().sum();
    assert_eq!(successful, 10);
    let stored = stored_portfolio(h, account.id, portfolio.data().id).await;
    assert_eq!(stored.unwrap().data().balances.cash, Money::ZERO);
}

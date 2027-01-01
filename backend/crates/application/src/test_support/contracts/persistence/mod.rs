use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    AccountId, InstrumentId, OrderId, OrderStatus, Portfolio, PortfolioId, SecurityId, UserId,
};
use tokio::time::{Instant, sleep};

use crate::ports::{
    AccountError, AccountPersistence, AccountUnitOfWork, NewAccount, OrderUnitOfWork,
    RegistrationUnitOfWorkFactory, RepositoryError, StoredOrder,
};
use crate::settlement::contract::open;
use crate::test_support::samples::{Purchase, Samples, Trader};

pub mod accounts;
pub mod cleanup;
pub mod codes;
pub mod deletion;
pub mod idempotency;
pub mod locking;
pub mod sessions;
pub mod trading;
pub mod users;

/// Connects the persistence cases to one adapter with its own empty storage.
#[async_trait]
pub trait PersistenceHarness: Send + Sync {
    fn persistence(&self) -> Arc<dyn AccountPersistence>;

    /// Must use the same storage as [`persistence`](Self::persistence).
    fn registration(&self) -> Arc<dyn RegistrationUnitOfWorkFactory>;

    /// How long the adapter waits for a locked account. A few hundred milliseconds keep
    /// the tests fast.
    fn lock_limit(&self) -> Duration;

    /// Stores a user, whom an account refers to, with the password hash
    /// [`PREPARED_HASH`](crate::test_support::samples::PREPARED_HASH).
    async fn prepare_user(&self, id: UserId);
}

#[async_trait]
pub trait TradingHarness: PersistenceHarness {
    /// Stores a listing and its security, which orders, trades and holdings refer to.
    async fn prepare_listing(&self, id: InstrumentId, security_id: SecurityId);

    /// The committed status changes of an order, in the order they happened. No port
    /// reads them.
    async fn order_history(&self, id: OrderId) -> Vec<(Option<OrderStatus>, OrderStatus)>;
}

/// Stores an account with one funded portfolio through the registration port.
pub(crate) async fn register(
    h: &(impl PersistenceHarness + ?Sized),
    samples: &Samples,
    capital: i64,
) -> (NewAccount, Portfolio) {
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let portfolio = samples.portfolio(account.id, capital);
    let mut tx = h.registration().begin().await.unwrap();
    let store = tx.new_account().insert_account(account).await.unwrap();
    store.portfolios().insert(&portfolio).await.unwrap();
    let credit = samples.initial_credit(&portfolio);
    store.ledger().append(&[credit]).await.unwrap();
    tx.commit().await.unwrap();
    (account, portfolio)
}

pub(crate) async fn trader(
    h: &(impl TradingHarness + ?Sized),
    samples: &Samples,
    capital: i64,
) -> Trader {
    let (account, portfolio) = register(h, samples, capital).await;
    let trader = Trader {
        account,
        portfolio,
        instrument_id: samples.id(InstrumentId::from_uuid),
        security_id: samples.id(SecurityId::from_uuid),
    };
    h.prepare_listing(trader.instrument_id, trader.security_id)
        .await;
    trader
}

/// How long a case keeps trying to lock an account that others use too. Much longer than
/// any case needs, so only a lock that is never released reaches it.
const RETRY_LIMIT: Duration = Duration::from_secs(10);

/// Fails the case if the account has been busy for too long: without a limit, an adapter
/// that never releases a lock would make the case run forever instead of failing.
async fn pause_before_retry(started: Instant) {
    assert!(
        started.elapsed() < RETRY_LIMIT,
        "the account stays locked: a transaction did not release its lock"
    );
    sleep(Duration::from_millis(5)).await;
}

/// Locks an account for management, trying again while it is busy.
pub(crate) async fn manage(
    persistence: &dyn AccountPersistence,
    id: AccountId,
) -> Box<dyn AccountUnitOfWork> {
    let started = Instant::now();
    loop {
        match persistence.begin_for_management(id).await {
            Ok(tx) => return tx,
            Err(AccountError::AccountBusy) => pause_before_retry(started).await,
            Err(error) => panic!("cannot lock the account: {error}"),
        }
    }
}

/// The committed state of a portfolio.
pub(crate) async fn stored_portfolio(
    h: &(impl PersistenceHarness + ?Sized),
    account_id: AccountId,
    id: PortfolioId,
) -> Option<Portfolio> {
    let mut tx = manage(&*h.persistence(), account_id).await;
    let found = tx.store().find_portfolio(id).await.unwrap();
    tx.rollback().await.unwrap();
    found
}

/// Archives the portfolio and opens another one, as a reset does.
pub(crate) async fn replace_portfolio(
    h: &(impl PersistenceHarness + ?Sized),
    samples: &Samples,
    portfolio: &Portfolio,
) -> Portfolio {
    let data = portfolio.data();
    let next = samples.portfolio(data.account_id, data.initial_capital.paise());
    let mut tx = manage(&*h.persistence(), data.account_id).await;
    let old = crate::test_support::samples::archived(portfolio);
    let portfolios = tx.store().portfolios();
    portfolios.save(&old, data.version).await.unwrap();
    portfolios.insert(&next).await.unwrap();
    tx.commit().await.unwrap();
    next
}

pub(crate) const DUPLICATE: Result<(), RepositoryError> = Err(RepositoryError::Duplicate);
pub(crate) const NOT_FOUND: Result<(), RepositoryError> = Err(RepositoryError::NotFound);
pub(crate) const MISSING: Result<(), RepositoryError> = Err(RepositoryError::MissingReference);
pub(crate) const NOT_WRITABLE: Result<(), RepositoryError> = Err(RepositoryError::NotWritable);
pub(crate) const WRONG_ACCOUNT: Result<(), RepositoryError> = Err(RepositoryError::WrongAccount);

/// Locks an account for an order, trying again while it is busy.
pub(crate) async fn begin_order(
    persistence: &dyn AccountPersistence,
    id: AccountId,
) -> Box<dyn OrderUnitOfWork> {
    let started = Instant::now();
    loop {
        match persistence.begin_for_order(id).await {
            Ok(tx) => return tx,
            Err(AccountError::AccountBusy) => pause_before_retry(started).await,
            Err(error) => panic!("cannot lock the account: {error}"),
        }
    }
}

/// How many separate writes a purchase needs.
pub(crate) const PURCHASE_STEPS: usize = 6;

/// One of the writes of a purchase, in the order in which the services will make them.
pub(crate) async fn purchase_step(
    tx: &mut dyn OrderUnitOfWork,
    purchase: &Purchase,
    step: usize,
) -> Result<(), RepositoryError> {
    let p = purchase;
    match step {
        0 => {
            let orders = tx.orders();
            orders
                .insert(&p.received, &p.received_event, &p.details)
                .await
        }
        1 => open(tx.settlement()).trades().insert(&p.trade).await,
        2 => open(tx.settlement()).ledger().append(&p.entries).await,
        3 => open(tx.settlement()).holdings().save(&p.holding).await,
        4 => {
            let version = p.portfolio_before.data().version;
            let store = open(tx.settlement());
            store.portfolios().save(&p.portfolio, version).await
        }
        _ => {
            let orders = tx.orders();
            orders.record_transition(&p.filled, &p.filled_event).await
        }
    }
}

/// Stores a whole purchase in a transaction that stays open.
pub(crate) async fn write_purchase(tx: &mut dyn OrderUnitOfWork, purchase: &Purchase) {
    for step in 0..PURCHASE_STEPS {
        purchase_step(tx, purchase, step).await.unwrap();
    }
}

/// Buys on top of the initial state of the trader, and commits.
pub(crate) async fn buy(
    h: &(impl TradingHarness + ?Sized),
    samples: &Samples,
    trader: &Trader,
    shares: i64,
) -> Purchase {
    let purchase = samples.purchase(trader, &trader.portfolio, None, shares);
    let mut tx = begin_order(&*h.persistence(), trader.account.id).await;
    write_purchase(&mut *tx, &purchase).await;
    tx.commit().await.unwrap();
    purchase
}

/// Fails unless every record of the purchase is stored, or none of them.
pub(crate) async fn assert_stored(
    h: &(impl TradingHarness + ?Sized),
    purchase: &Purchase,
    stored: bool,
) {
    let p = purchase;
    let account_id = p.received.account_id();
    let portfolio_id = p.received.portfolio_id();
    let mut tx = begin_order(&*h.persistence(), account_id).await;
    let key = p.received.client_order_id();
    let order = tx.orders().find_by_client_order_id(key).await;
    let expected = StoredOrder {
        order: p.filled.clone(),
        details: p.details.clone(),
    };
    assert_eq!(order, Ok(stored.then_some(expected)));
    let trade = tx.trade_history().find_by_order(p.received.id()).await;
    assert_eq!(trade, Ok(stored.then(|| p.trade.clone())));
    let holdings = tx.account().open_holdings(portfolio_id).await;
    let expected: Vec<_> = stored.then(|| p.holding.clone()).into_iter().collect();
    assert_eq!(holdings, Ok(expected));
    let expected = if stored {
        p.portfolio
    } else {
        p.portfolio_before
    };
    let portfolio = tx.account().find_portfolio(portfolio_id).await;
    assert_eq!(portfolio, Ok(Some(expected)));
    tx.rollback().await.unwrap();

    let mut tx = manage(&*h.persistence(), account_id).await;
    let balance = tx.store().ledger().balance(portfolio_id).await;
    assert_eq!(balance, Ok(expected.data().balances.cash));
    tx.rollback().await.unwrap();

    let history = h.order_history(p.received.id()).await;
    let steps = [p.received_event, p.filled_event];
    let expected: Vec<_> = steps.iter().map(|e| (e.from(), e.to())).collect();
    assert_eq!(history, if stored { expected } else { Vec::new() });
}

/// Runs one operation in a transaction for an order, and expects its refusal and that of
/// the commit.
macro_rules! refused {
    ($h:expr, $account:expr, $tx:ident => $operation:expr, $expected:expr) => {{
        let mut $tx =
            $crate::test_support::contracts::persistence::begin_order(&*$h.persistence(), $account)
                .await;
        assert_eq!($operation.await, $expected);
        let commit = $tx.commit().await;
        assert_eq!(commit, Err($crate::ports::CommitError::RolledBack));
    }};
}
pub(crate) use refused;

//! What the contract cannot say about accounts, because it knows no SQL. Every test compares
//! the tables themselves, read by their owner over another connection.

use application::ports::{
    AccountError, AccountPersistence as _, AccountStore, AccountUnitOfWork, Clock as _,
    CommitError, NewAccount, RegistrationUnitOfWorkFactory as _, RepositoryError,
};
use application::test_support::contracts::PersistenceHarness as _;
use application::test_support::samples::{Samples, Trader, archived, at, closing_quote, spend};
use domain::{
    Balances, DomainError, InstrumentId, LedgerEntryKind, Money, Portfolio, PortfolioData,
    PortfolioStatus, SecurityId, Side, TimeRange, TradeId,
};
use infrastructure::SystemClock;
use sqlx::PgPool;
use tokio::task::JoinSet;

use super::contracts::PostgresHarness;
use super::{column, run};

const CAPITAL: i64 = 100_000;

/// Every row of every table of an account.
pub const EVERYTHING: &str = "
    SELECT 'user ' || u::text FROM users u
    UNION ALL SELECT 'account ' || a::text FROM accounts a
    UNION ALL SELECT 'portfolio ' || p::text FROM portfolios p
    UNION ALL SELECT 'entry ' || e::text FROM cash_ledger_entries e
    ORDER BY 1";

/// Portfolios whose cash differs from the sum of their entries.
pub const UNBALANCED: &str = "
    SELECT p.id::text FROM portfolios p LEFT JOIN cash_ledger_entries e ON e.portfolio_id = p.id
    GROUP BY p.id HAVING p.cash_balance_paise <> coalesce(sum(e.amount_paise), 0)";

/// Stores an account with this portfolio and its credit.
pub async fn register(h: &PostgresHarness, samples: &Samples, capital: i64) -> Trader {
    let account = samples.account();
    let portfolio = samples.portfolio(account.id, capital);
    store(h, samples, account, &portfolio).await;
    Trader {
        account,
        portfolio,
        instrument_id: samples.id(InstrumentId::from_uuid),
        security_id: samples.id(SecurityId::from_uuid),
    }
}

async fn store(h: &PostgresHarness, samples: &Samples, account: NewAccount, first: &Portfolio) {
    h.prepare_user(account.user_id).await;
    let mut tx = h.accounts.begin().await.unwrap();
    let store = tx.new_account().insert_account(account).await.unwrap();
    store.portfolios().insert(first).await.unwrap();
    let credit = samples.initial_credit(first);
    store.ledger().append(&[credit]).await.unwrap();
    tx.commit().await.unwrap();
}

pub async fn lock(h: &PostgresHarness, trader: &Trader) -> Box<dyn AccountUnitOfWork> {
    let begun = h.accounts.begin_for_management(trader.account.id).await;
    begun.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn every_value_is_stored_exactly(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let account = NewAccount {
        created_at: SystemClock.now(),
        ..samples.account()
    };
    let simple = samples.portfolio(account.id, 7);
    let extreme = Portfolio::new(PortfolioData {
        initial_capital: Money::from_paise(i64::MAX),
        balances: Balances {
            cash: Money::from_paise(i64::MAX - 1),
            realized_pnl_gross: Money::from_paise(i64::MIN),
            realized_pnl_net: Money::from_paise(-3),
            charges_total: Money::from_paise(4),
        },
        version: i64::MAX as u64,
        created_at: SystemClock.now(),
        ..*simple.data()
    })
    .unwrap();
    store(&h, &samples, account, &extreme).await;

    let sql = "SELECT concat_ws(' ', a.account_kind, a.id = p.account_id, p.status,
                   p.initial_capital_paise, p.cash_balance_paise, p.realized_pnl_gross_paise,
                   p.realized_pnl_net_paise, p.charges_total_paise, p.version,
                   coalesce(p.archived_at::text, '-'),
                   e.entry_type, e.amount_paise, e.balance_after_paise)
               FROM users u JOIN accounts a ON a.user_id = u.id
               JOIN portfolios p ON p.account_id = a.id
               JOIN cash_ledger_entries e ON e.portfolio_id = p.id";
    let max = i64::MAX;
    let expected = format!(
        "PAPER t ACTIVE {max} {} {} -3 4 {max} - INITIAL_CREDIT {max} {max}",
        max - 1,
        i64::MIN
    );
    assert_eq!(column(&h.owner, sql).await, [expected]);

    let mut tx = h.accounts.begin_for_management(account.id).await.unwrap();
    let read = tx.store().active_portfolio().await;
    assert_eq!(read, Ok(Some(extreme)), "with the time of the real clock");
    let balance = tx.store().ledger().balance(extreme.data().id).await;
    assert_eq!(balance, Ok(Money::from_paise(max)));
    tx.rollback().await.unwrap();

    let id = extreme.data().id;
    let read = h.accounts.read_balances(account.id, id).await;
    assert_eq!(read, Ok(extreme.data().balances));
    h.database.close().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_archived_portfolio_keeps_its_time(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let now = SystemClock.now();
    let old = Portfolio::new(PortfolioData {
        status: PortfolioStatus::Archived { at: now },
        ..*archived(&trader.portfolio).data()
    });
    let old = old.unwrap();
    let mut tx = lock(&h, &trader).await;
    tx.store().portfolios().save(&old, 1).await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = lock(&h, &trader).await;
    let stored = tx.store().find_portfolio(old.data().id).await;
    assert_eq!(stored, Ok(Some(old)));
    assert_eq!(tx.store().active_portfolio().await, Ok(None));
    drop(tx);
    h.database.close().await;
}

/// Neither a wrong value nor one that does not fit is stored or handed out.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn impossible_values_are_never_passed_on(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let id = trader.portfolio.data().id;
    let before = column(&h.owner, EVERYTHING).await;
    let overflow = RepositoryError::InvalidRecord(DomainError::Overflow);

    let too_new = Portfolio::new(PortfolioData {
        version: u64::MAX,
        ..*trader.portfolio.data()
    });
    let mut tx = lock(&h, &trader).await;
    let saved = tx.store().portfolios().save(&too_new.unwrap(), 1).await;
    assert_eq!(saved, Err(overflow));
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert_eq!(column(&h.owner, EVERYTHING).await, before);

    // The rest cannot happen unless the constraints are gone.
    let damage = "
        DROP INDEX cash_ledger_entries_one_initial_credit;
        INSERT INTO cash_ledger_entries
            SELECT gen_random_uuid(), id, 'INITIAL_CREDIT', 9223372036854775807,
                   9223372036854775807, now() FROM portfolios;
        ALTER TABLE portfolios DROP CONSTRAINT portfolios_cash_balance_paise_check;
        UPDATE portfolios SET cash_balance_paise = -1";
    run(&h.owner, damage).await.unwrap();
    let mut tx = lock(&h, &trader).await;
    let balance = tx.store().ledger().balance(id).await;
    assert_eq!(balance, Err(overflow));
    drop(tx);
    let mut tx = lock(&h, &trader).await;
    let negative = DomainError::NegativeAmount { paise: -1 };
    let found = tx.store().find_portfolio(id).await;
    assert_eq!(found, Err(RepositoryError::InvalidRecord(negative)));
    drop(tx);
    h.database.close().await;
}

/// No trade is stored yet, so an entry that names one refers to nothing.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_entry_of_a_trade_is_refused(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let trader = register(&h, &samples, CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let trade_id = samples.id(TradeId::from_uuid);
    for (kind, amount) in [
        (LedgerEntryKind::BuyDebit { trade_id }, -1),
        (LedgerEntryKind::SellCredit { trade_id }, 1),
        (LedgerEntryKind::ChargesDebit { trade_id }, -1),
    ] {
        let after = Money::from_paise(CAPITAL + amount);
        let id = trader.portfolio.data().id;
        let entry = samples.entry(id, kind, Money::from_paise(amount), after);
        let mut tx = lock(&h, &trader).await;
        let appended = tx.store().ledger().append(&[entry]).await;
        assert_eq!(appended, Err(RepositoryError::MissingReference));
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    }
    assert_eq!(column(&h.owner, EVERYTHING).await, before);
    h.database.close().await;
}

/// The first error stays, and nothing that follows reaches the tables.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failed_transaction_accepts_nothing_more(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let mut tx = lock(&h, &trader).await;
    let store = tx.store();
    let next = spend(&trader.portfolio, 1);
    store.portfolios().save(&next, 1).await.unwrap();
    let conflict = Err(RepositoryError::VersionConflict);
    assert_eq!(store.portfolios().save(&next, 1).await, conflict);
    let valid = store.portfolios().save(&spend(&next, 1), 2).await;
    assert_eq!(valid, conflict);
    assert_eq!(store.active_portfolio().await.map(drop), conflict);
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    assert_eq!(column(&h.owner, EVERYTHING).await, before);
    h.database.close().await;
}

/// The operations of Phase 7. None gives an empty answer, which would be a false one.
/// Writing trades is reachable only for settlement, inside `application`.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn operations_without_a_table_are_refused(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let trader = register(&h, &samples, CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let id = trader.account.id;
    let portfolio_id = trader.portfolio.data().id;
    let security_id = trader.security_id;
    let unsupported = Err(RepositoryError::Unsupported);
    let period = TimeRange::new(at(0), at(1)).unwrap();
    let (order, event) = samples.order(&trader, Side::Buy, 1);
    let details = samples.details();

    macro_rules! refused {
        ($begin:ident, $tx:ident => $operation:expr) => {{
            let mut $tx = h.accounts.$begin(id).await.unwrap();
            assert_eq!($operation.await.map(drop), unsupported);
            assert_eq!($tx.commit().await, Err(CommitError::RolledBack));
        }};
    }
    let key = order.client_order_id();
    refused!(begin_for_order, tx => tx.orders().find_by_client_order_id(key));
    refused!(begin_for_order, tx => tx.orders().insert(&order, &event, &details));
    refused!(begin_for_order, tx => tx.orders().record_transition(&order, &event));
    refused!(begin_for_order, tx => tx.trade_history().find_by_order(order.id()));
    refused!(begin_for_order, tx => tx.trade_history().has_sale_between(portfolio_id, security_id, period));
    refused!(begin_for_order, tx => tx.account().find_holding(portfolio_id, security_id));
    refused!(begin_for_order, tx => tx.account().open_holdings(portfolio_id));
    let holding = samples.holding(&trader, 1);
    refused!(begin_for_management, tx => tx.store().holdings().save(&holding));
    let quote = application::ports::SecurityClosingQuote {
        security_id,
        quote: closing_quote(trader.instrument_id),
    };
    let quotes = [quote];
    refused!(begin_for_management, tx => tx.store().holdings().record_closing_quotes(portfolio_id, &quotes));
    let read = h.accounts.read_holdings(id, portfolio_id).await;
    let refused = AccountError::Repository(RepositoryError::Unsupported);
    assert_eq!(read, Err(refused));
    assert_eq!(column(&h.owner, EVERYTHING).await, before);
    h.database.close().await;
}

/// Tries every operation on the records of someone else.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn no_operation_touches_another_account(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let own = register(&h, &samples, CAPITAL).await;
    let other = register(&h, &samples, CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let foreign = other.portfolio;
    // Claims that the portfolio of the other account belongs to this one.
    let stolen = Portfolio::new(PortfolioData {
        account_id: own.account.id,
        ..*spend(&foreign, 1).data()
    });
    let stolen = stolen.unwrap();
    let wrong = Err(RepositoryError::WrongAccount);

    for attempt in 0..4 {
        let mut tx = lock(&h, &own).await;
        let store: &mut dyn AccountStore = tx.store();
        let result = match attempt {
            0 => store.portfolios().save(&spend(&foreign, 1), 1).await,
            1 => store.portfolios().save(&stolen, 1).await,
            2 => {
                let credit = samples.initial_credit(&foreign);
                store.ledger().append(&[credit]).await
            }
            _ => {
                let new = samples.portfolio(other.account.id, CAPITAL);
                store.portfolios().insert(&new).await
            }
        };
        assert_eq!(result, wrong, "attempt {attempt}");
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    }
    assert_eq!(column(&h.owner, EVERYTHING).await, before);
    h.database.close().await;
}

/// Two servers have nothing in common but the database, as here two separate pools.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn two_servers_cannot_spend_the_same_money(pool: PgPool) {
    let first = PostgresHarness::new(pool.clone()).await;
    let second = PostgresHarness::new(pool).await;
    let trader = register(&first, &Samples::default(), CAPITAL).await;
    let id = trader.account.id;

    let holder = lock(&first, &trader).await;
    let busy = second.accounts.begin_for_order(id).await;
    assert_eq!(busy.err(), Some(AccountError::AccountBusy));
    holder.rollback().await.unwrap();

    first.open_connections().await;
    second.open_connections().await;
    let cost = CAPITAL / 10;
    let mut tasks = JoinSet::new();
    for number in 0..40 {
        let servers = [&first, &second];
        let accounts = servers[number % 2].persistence();
        tasks.spawn(async move {
            let mut tx = loop {
                match accounts.begin_for_management(id).await {
                    Ok(tx) => break tx,
                    Err(AccountError::AccountBusy) => {}
                    Err(error) => panic!("{error}"),
                }
            };
            let current = tx.store().active_portfolio().await.unwrap().unwrap();
            tokio::task::yield_now().await;
            if current.data().balances.cash < Money::from_paise(cost) {
                tx.rollback().await.unwrap();
                return 0;
            }
            let version = current.data().version;
            let next = spend(&current, cost);
            tx.store().portfolios().save(&next, version).await.unwrap();
            tx.commit().await.unwrap();
            1
        });
    }
    let successful: u32 = tasks.join_all().await.into_iter().sum();
    assert_eq!(successful, 10);
    let stored = "SELECT cash_balance_paise || ' ' || version FROM portfolios";
    assert_eq!(column(&first.owner, stored).await, ["0 11"]);
    first.database.close().await;
    second.database.close().await;
}

/// Data is still there after every connection has ended.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_restarted_server_finds_everything(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    assert_eq!(before.len(), 4, "{before:?}");
    assert_eq!(column(&h.owner, UNBALANCED).await, [""; 0]);
    h.database.close().await;
    assert!(h.accounts.begin_for_order(trader.account.id).await.is_err());

    let h = PostgresHarness::new(h.owner).await;
    let mut tx = lock(&h, &trader).await;
    let active = tx.store().active_portfolio().await;
    assert_eq!(active, Ok(Some(trader.portfolio)));
    drop(tx);
    assert_eq!(column(&h.owner, EVERYTHING).await, before);
    h.database.close().await;
}

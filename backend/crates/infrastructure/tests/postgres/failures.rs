//! Lost connections and abandoned work. What was stored is always read from the tables over
//! a connection that did not fail.

use std::fmt::{Debug, Write as _};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use application::ports::{
    AccountError, AccountManagement as _, AccountPersistence as _, AccountUnitOfWork, CommitError,
    IdGenerator, NewAccount, RegistrationUnitOfWorkFactory as _, RepositoryError, UnitOfWorkError,
};
use application::test_support::contracts::{AccountProviderHarness as _, PersistenceHarness as _};
use application::test_support::samples::{Samples, Trader, spend};
use domain::Money;
use infrastructure::{
    AccountLimits, Database, PostgresAccounts, SystemClock, UuidV7Generator, VirtualAccountAdapter,
};
use sqlx::PgPool;
use tokio::time::timeout;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};
use uuid::Uuid;

use super::accounts::{EVERYTHING, UNBALANCED, lock, register};
use super::contracts::{LIMITS, PostgresHarness};
use super::relay::{Line, Relay};
use super::{Access, column, run};

const CAPITAL: i64 = 100_000;

/// The adapter behind a line that can fail.
struct Remote {
    relay: Relay,
    database: Database,
    accounts: PostgresAccounts,
}

impl Remote {
    async fn new(pool: &PgPool, limits: AccountLimits) -> Self {
        let access = Access::new(pool);
        let relay = Relay::to(&access.port.to_string());
        let database = access.connect_at(relay.port.parse().unwrap()).await;
        Self {
            accounts: database.accounts(limits),
            relay,
            database,
        }
    }

    /// A transaction that has changed the balance and not committed it.
    async fn spending(&self, trader: &Trader) -> Box<dyn AccountUnitOfWork> {
        let id = trader.account.id;
        let mut tx = self.accounts.begin_for_management(id).await.unwrap();
        let next = spend(&trader.portfolio, 1);
        tx.store().portfolios().save(&next, 1).await.unwrap();
        tx
    }
}

/// Opening through the provider, with the IDs and the clock of the server.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_opened_account_has_its_capital_and_nothing_else(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let account = Samples::default().account();
    h.prepare_user(account.user_id).await;
    let accounts = Arc::new(h.accounts.clone());
    let provider =
        VirtualAccountAdapter::new(accounts, Arc::new(UuidV7Generator), Arc::new(SystemClock));
    let capital = Money::from_paise(100_000_000);
    let mut tx = h.registration().begin().await.unwrap();
    let opened = provider.open_account(tx.new_account(), account, capital);
    let portfolio = opened.await.unwrap();
    tx.commit().await.unwrap();

    let sql = "SELECT concat_ws(' ', a.id, a.account_kind, p.id, p.status,
                   p.initial_capital_paise, p.cash_balance_paise, p.realized_pnl_gross_paise,
                   p.realized_pnl_net_paise, p.charges_total_paise, p.version, e.entry_type,
                   e.amount_paise, e.balance_after_paise, e.created_at = p.created_at)
               FROM users u FULL JOIN accounts a ON a.user_id = u.id
               FULL JOIN portfolios p ON p.account_id = a.id
               FULL JOIN cash_ledger_entries e ON e.portfolio_id = p.id";
    let (account_id, id) = (account.id.as_uuid(), portfolio.data().id.as_uuid());
    let expected = format!(
        "{account_id} PAPER {id} ACTIVE 100000000 100000000 0 0 0 1 \
         INITIAL_CREDIT 100000000 100000000 t"
    );
    assert_eq!(column(&h.owner, sql).await, [expected]);
    assert_eq!(column(&h.owner, UNBALANCED).await, [""; 0]);
    let stored = h.accounts.read_balances(account.id, portfolio.data().id);
    assert_eq!(stored.await, Ok(portfolio.data().balances));
    h.database.close().await;
}

/// Gives these IDs, the last one first.
struct Planned(Mutex<Vec<Uuid>>);

impl IdGenerator for Planned {
    fn new_id(&self) -> Uuid {
        self.0.lock().unwrap().pop().unwrap()
    }
}

/// Every step fails once, and the steps before it are undone.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_opening_that_fails_at_any_step_leaves_nothing(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let existing = register(&h, &samples, CAPITAL).await;
    let entry = column(&h.owner, "SELECT id::text FROM cash_ledger_entries").await;
    let used_entry = Uuid::parse_str(&entry[0]).unwrap();
    let used_portfolio = existing.portfolio.data().id.as_uuid();
    let new = || UuidV7Generator.new_id();
    let user = samples.account();
    h.prepare_user(user.user_id).await;
    let before = column(&h.owner, EVERYTHING).await;

    let second_of_user = NewAccount {
        user_id: existing.account.user_id,
        ..user
    };
    for (step, account, portfolio, credit) in [
        ("account", second_of_user, new(), new()),
        ("portfolio", user, used_portfolio, new()),
        ("credit", user, new(), used_entry),
    ] {
        let ids = Planned(Mutex::new(vec![credit, portfolio]));
        let provider = VirtualAccountAdapter::new(
            Arc::new(h.accounts.clone()),
            Arc::new(ids),
            Arc::new(SystemClock),
        );
        let mut tx = h.accounts.begin().await.unwrap();
        let capital = Money::from_paise(CAPITAL);
        let opened = provider.open_account(tx.new_account(), account, capital);
        let duplicate = AccountError::Repository(RepositoryError::Duplicate);
        assert_eq!(opened.await, Err(duplicate), "{step}");
        assert_eq!(tx.commit().await, Err(CommitError::RolledBack), "{step}");
        assert_eq!(column(&h.owner, EVERYTHING).await, before, "{step}");
    }

    // The same user can still open one.
    let mut tx = h.accounts.begin().await.unwrap();
    let capital = Money::from_paise(CAPITAL);
    let provider = h.provider();
    let opened = provider.open_account(tx.new_account(), user, capital);
    opened.await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(column(&h.owner, EVERYTHING).await.len(), 8);
    h.database.close().await;
}

/// The caller stops waiting for a statement and goes on to the commit. Nobody knows then
/// whether the statement had an effect.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn work_after_an_abandoned_operation_is_never_committed(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let before = column(&h.owner, EVERYTHING).await;

    // The second registration of a user waits for the first.
    let mut first = h.accounts.begin().await.unwrap();
    let inserted = first.new_account().insert_account(account).await;
    inserted.unwrap();
    let mut second = h.accounts.begin().await.unwrap();
    let other = NewAccount {
        id: samples.account().id,
        ..account
    };
    let waiting = second.new_account().insert_account(other);
    let abandoned = timeout(LIMITS.lock / 5, waiting).await;
    assert!(abandoned.is_err(), "it did not wait");
    assert_eq!(second.commit().await, Err(CommitError::RolledBack));
    first.rollback().await.unwrap();
    assert_eq!(column(&h.owner, EVERYTHING).await, before);

    let trader = register(&h, &samples, CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let mut tx = lock(&h, &trader).await;
    let next = spend(&trader.portfolio, 1);
    // Sent at the first poll, and not waited for. A fast database may already have answered by
    // then. Nothing was abandoned in that case, and the commit must keep the change.
    let save = timeout(Duration::ZERO, tx.store().portfolios().save(&next, 1)).await;
    let committed = tx.commit().await;
    assert_eq!(committed.is_ok(), save.is_ok());
    let after = column(&h.owner, EVERYTHING).await;
    assert_eq!(after != before, save.is_ok());
    h.database.close().await;
}

/// PostgreSQL ends the session, for example because an administrator stops it.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_terminated_session_stores_nothing(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    // Only the role itself may end its sessions.
    let server = Access::new(&h.owner).as_server(&h.owner).await;
    let terminate = "SELECT pg_terminate_backend(pid, 5000)::text FROM pg_stat_activity
                     WHERE datname = current_database() AND state = 'idle in transaction'";
    for uses_it_again in [true, false] {
        let mut tx = lock(&h, &trader).await;
        let next = spend(&trader.portfolio, 1);
        tx.store().portfolios().save(&next, 1).await.unwrap();
        assert_eq!(column(&server, terminate).await, ["true"]);
        if uses_it_again {
            let read = tx.store().active_portfolio().await;
            assert_eq!(read, Err(RepositoryError::Unavailable));
            assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
        } else {
            // The adapter learns of it only now, so it cannot exclude that it was stored.
            assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
        }
        assert_eq!(column(&h.owner, EVERYTHING).await, before);
    }
    let mut tx = lock(&h, &trader).await;
    let active = tx.store().active_portfolio().await;
    assert_eq!(active, Ok(Some(trader.portfolio)), "it works again");
    drop(tx);
    server.close().await;
    h.database.close().await;
}

/// The two cases look the same to the adapter, and only the tables tell them apart.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_line_lost_during_the_commit_leaves_the_outcome_unknown(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let remote = Remote::new(&h.owner, LIMITS).await;
    let state = "SELECT cash_balance_paise || ' ' || version FROM portfolios";
    for (line, stored) in [
        (Line::LosesCommit, "100000 1"),
        (Line::LosesAnswer, "99999 2"),
    ] {
        let tx = remote.spending(&trader).await;
        remote.relay.set(line);
        assert_eq!(tx.commit().await, Err(CommitError::OutcomeUnknown));
        assert_eq!(remote.relay.line(), Line::Closed, "{line:?}");
        assert_eq!(column(&h.owner, state).await, [stored], "{line:?}");
        remote.relay.set(Line::Works);
        let id = trader.account.id;
        let again = remote.accounts.begin_for_management(id).await.unwrap();
        again.rollback().await.unwrap();
    }
    remote.database.close().await;
    h.database.close().await;
}

/// Nothing arrives, not even an error.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_silent_line_is_given_up_in_time(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let trader = register(&h, &Samples::default(), CAPITAL).await;
    let before = column(&h.owner, EVERYTHING).await;
    let limits = AccountLimits {
        lock: Duration::from_secs(1),
        answer: Duration::from_secs(2),
    };
    // Every way to wait for an answer, each with a line of its own.
    for ending in ["read", "commit", "rollback", "begin"] {
        let remote = Remote::new(&h.owner, limits).await;
        let mut tx = remote.spending(&trader).await;
        remote.relay.set(Line::Silent);
        let start = Instant::now();
        match ending {
            "read" => {
                let read = tx.store().active_portfolio().await;
                assert_eq!(read, Err(RepositoryError::Unavailable));
                drop(tx);
            }
            "commit" => {
                let committed = tx.commit().await;
                assert_eq!(committed, Err(CommitError::OutcomeUnknown));
            }
            "rollback" => {
                let undone = tx.rollback().await;
                assert_eq!(undone, Err(UnitOfWorkError::Unavailable));
            }
            _ => {
                let begun = remote.accounts.begin_for_order(trader.account.id).await;
                let unavailable = RepositoryError::Unavailable.into();
                assert_eq!(begun.err(), Some(unavailable));
                drop(tx);
            }
        }
        let waited = start.elapsed();
        assert!(waited < Duration::from_secs(4), "{ending}: {waited:?}");
        remote.relay.set(Line::Closed);
        // PostgreSQL notices the lost line, undoes the change and releases the account.
        let mut tx = lock(&h, &trader).await;
        let active = tx.store().active_portfolio().await;
        assert_eq!(active, Ok(Some(trader.portfolio)), "{ending}");
        drop(tx);
        assert_eq!(column(&h.owner, EVERYTHING).await, before, "{ending}");
    }
    h.database.close().await;
}

/// Collects what the adapter logs.
#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<String>>);

impl Log {
    pub fn text(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

impl Visit for Log {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let mut text = self.0.lock().unwrap();
        writeln!(text, "{field}={value:?}").unwrap();
    }
}

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("infrastructure")
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// PostgreSQL names every value of a refused row in its message.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_log_names_the_reason_but_no_values(pool: PgPool) {
    let h = PostgresHarness::new(pool).await;
    let samples = Samples::default();
    let account = samples.account();
    h.prepare_user(account.user_id).await;
    let refuse = "ALTER TABLE accounts ADD CONSTRAINT nobody CHECK (account_kind = 'NONE')";
    run(&h.owner, refuse).await.unwrap();

    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    let mut tx = h.accounts.begin().await.unwrap();
    let inserted = tx.new_account().insert_account(account).await;
    assert_eq!(inserted.err(), Some(RepositoryError::Unavailable));
    assert_eq!(tx.commit().await, Err(CommitError::RolledBack));
    drop(guard);

    let text = log.text();
    for part in ["operation=\"insert an account\"", "23514", "nobody"] {
        assert!(text.contains(part), "{part} is missing: {text}");
    }
    let access = Access::new(&h.owner);
    for secret in [
        &account.id.as_uuid().to_string(),
        &account.user_id.as_uuid().to_string(),
        &"Failing row".to_owned(),
        &access.server,
        &access.migrator,
    ] {
        assert!(!text.contains(secret), "{text}");
    }
    h.database.close().await;
}

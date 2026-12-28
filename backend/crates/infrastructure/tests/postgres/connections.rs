//! The connections of a server (ADR-0009): transactions, plain reads and the check have their
//! own, and one that never answers again is closed.

use std::time::{Duration, Instant};

use application::ports::{
    AccountError, AccountPersistence as _, RegistrationUnitOfWork,
    RegistrationUnitOfWorkFactory as _, RepositoryError, UnitOfWorkError, UserReader as _,
};
use domain::UserId;
use infrastructure::{AccountLimits, Database, DatabaseError};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::sleep;
use uuid::Uuid;

use super::accounts::register;
use super::contracts::{LIMITS, PostgresHarness};
use super::relay::Relay;
use super::{Access, column};

const FOR_TRANSACTIONS: usize = 6;
const FOR_READS: usize = 4;
/// How long a read waits for an answer, and a request for a free connection.
const READ_LIMIT: Duration = Duration::from_secs(5);
const ACQUIRE_LIMIT: Duration = Duration::from_secs(3);
/// For what else a slow computer does meanwhile.
const TOLERANCE: Duration = Duration::from_secs(2);

type Read = Result<bool, RepositoryError>;

/// Reads a user who does not exist.
async fn read(database: &Database) -> Read {
    let users = database.users();
    let found = users.find_profile(UserId::from_uuid(Uuid::nil())).await;
    found.map(|profile| profile.is_some())
}

async fn sessions(pool: &PgPool) -> usize {
    let sessions = "SELECT pid::text FROM pg_stat_activity
                    WHERE datname = current_database() AND application_name = 'bullion-server'";
    column(pool, sessions).await.len()
}

/// Makes every read of a user wait, until this transaction ends.
async fn block_reads(pool: &PgPool) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    let lock = sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE");
    lock.execute(&mut *tx).await.unwrap();
    tx
}

/// Starts as many reads as there are connections for them, and waits until PostgreSQL has got
/// them all.
async fn fill_reads(pool: &PgPool, database: &Database) -> Vec<JoinHandle<Read>> {
    let reads = (0..FOR_READS).map(|_| {
        let database = database.clone();
        tokio::spawn(async move { read(&database).await })
    });
    let reads = reads.collect();
    let waiting = "SELECT pid::text FROM pg_locks
                   WHERE relation = 'users'::regclass AND NOT granted";
    for _ in 0..200 {
        if column(pool, waiting).await.len() == FOR_READS {
            return reads;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("the reads do not wait for the table");
}

async fn hold_transactions(database: &Database) -> Vec<Box<dyn RegistrationUnitOfWork>> {
    let accounts = database.accounts(LIMITS);
    let mut open = Vec::new();
    for _ in 0..FOR_TRANSACTIONS {
        open.push(accounts.begin().await.unwrap());
    }
    open
}

fn assert_waited(start: Instant, expected: Duration) {
    let waited = start.elapsed();
    let limits = expected - Duration::from_millis(100)..expected + TOLERANCE;
    assert!(limits.contains(&waited), "{waited:?}, not {expected:?}");
}

/// A server behind a line that can be lost.
async fn remote(pool: &PgPool) -> (Relay, Database) {
    let access = Access::new(pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    (relay, database)
}

/// Waits a moment, because the relay notices a closed connection a little later.
async fn assert_given_up(relay: &Relay, expected: usize) {
    for _ in 0..40 {
        if relay.given_up() >= expected {
            break;
        }
        sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(relay.given_up(), expected);
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn each_purpose_has_its_own_connections(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    // Opened at the start and kept for the check.
    assert_eq!(sessions(&pool).await, 1);
    assert_eq!(database.ping().await, Ok(()));
    assert_eq!(sessions(&pool).await, 1);

    let open = hold_transactions(&database).await;
    let start = Instant::now();
    let next = database.accounts(LIMITS).begin().await;
    assert_eq!(next.err(), Some(UnitOfWorkError::Unavailable));
    assert_waited(start, ACQUIRE_LIMIT);
    // Neither a read nor the check waits for a transaction.
    let start = Instant::now();
    assert_eq!(read(&database).await, Ok(false));
    assert_eq!(database.ping().await, Ok(()));
    assert!(start.elapsed() < Duration::from_secs(1));

    // Nor does the check wait for a read.
    let block = block_reads(&pool).await;
    let reads = fill_reads(&pool, &database).await;
    let start = Instant::now();
    assert_eq!(database.ping().await, Ok(()));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(sessions(&pool).await, FOR_TRANSACTIONS + FOR_READS + 1);
    block.rollback().await.unwrap();
    for read in reads {
        assert_eq!(read.await.unwrap(), Ok(false));
    }

    for tx in open {
        tx.rollback().await.unwrap();
    }
    database.close().await;
    // PostgreSQL notices the end of a connection a little later.
    for _ in 0..100 {
        if sessions(&pool).await == 0 {
            break;
        }
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(sessions(&pool).await, 0);
    assert_eq!(read(&database).await, Err(RepositoryError::Unavailable));
    assert!(database.ping().await.is_err());
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn many_requests_never_need_more_connections(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let mut tasks = JoinSet::new();
    for number in 0..200 {
        let database = database.clone();
        tasks.spawn(async move {
            if number % 2 == 0 {
                // Abandoned without an end, as if the caller had gone away.
                drop(database.accounts(LIMITS).begin().await);
            } else {
                let _ = read(&database).await;
            }
        });
    }
    let mut most = 0;
    while !tasks.is_empty() {
        most = most.max(sessions(&pool).await);
        while tasks.try_join_next().is_some() {}
    }
    assert!((2..=11).contains(&most), "{most} connections");
    database.close().await;
}

/// The lines are lost while PostgreSQL works on the reads, and never come back.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_read_without_an_answer_closes_its_connection_and_frees_its_place(pool: PgPool) {
    let (relay, database) = remote(&pool).await;
    let block = block_reads(&pool).await;
    let start = Instant::now();
    let reads = fill_reads(&pool, &database).await;
    relay.lose_connections();
    block.rollback().await.unwrap();
    for read in reads {
        assert_eq!(read.await.unwrap(), Err(RepositoryError::Unavailable));
    }
    assert_waited(start, READ_LIMIT);
    // Those of the reads. The one of the check is lost too, but nobody has used it.
    assert_given_up(&relay, FOR_READS).await;

    // Every place is free: as many reads as before run at the same time.
    let block = block_reads(&pool).await;
    let reads = fill_reads(&pool, &database).await;
    block.rollback().await.unwrap();
    for read in reads {
        assert_eq!(read.await.unwrap(), Ok(false));
    }
    database.close().await;
}

/// For example because the app has closed its connection.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_abandoned_read_closes_its_connection_too(pool: PgPool) {
    let (relay, database) = remote(&pool).await;
    let block = block_reads(&pool).await;
    let reads = fill_reads(&pool, &database).await;
    relay.lose_connections();
    for read in reads {
        read.abort();
        assert!(read.await.unwrap_err().is_cancelled());
    }
    block.rollback().await.unwrap();
    let start = Instant::now();
    assert_eq!(read(&database).await, Ok(false));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_given_up(&relay, FOR_READS).await;
    database.close().await;
}

/// The lines are lost while nobody uses them. The next reads notice it.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn idle_connections_that_are_lost_are_replaced(pool: PgPool) {
    let (relay, database) = remote(&pool).await;
    let block = block_reads(&pool).await;
    let reads = fill_reads(&pool, &database).await;
    block.rollback().await.unwrap();
    for read in reads {
        assert_eq!(read.await.unwrap(), Ok(false));
    }
    // Until the connections are back in the pool.
    sleep(Duration::from_millis(200)).await;
    relay.lose_connections();
    let start = Instant::now();
    let attempts = (0..FOR_READS).map(|_| {
        let database = database.clone();
        tokio::spawn(async move { read(&database).await })
    });
    for attempt in attempts.collect::<Vec<_>>() {
        assert_eq!(attempt.await.unwrap(), Err(RepositoryError::Unavailable));
    }
    assert_waited(start, ACQUIRE_LIMIT);
    assert_given_up(&relay, FOR_READS).await;
    assert_eq!(read(&database).await, Ok(false));
    database.close().await;
}

/// The same for the balance of a portfolio, which has the limit of its adapter.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_balance_without_an_answer_closes_its_connection(pool: PgPool) {
    let h = PostgresHarness::new(pool.clone()).await;
    let samples = application::test_support::samples::Samples::default();
    let trader = register(&h, &samples, 100).await;
    let (relay, database) = remote(&pool).await;
    let limits = AccountLimits {
        answer: Duration::from_secs(1),
        ..LIMITS
    };
    let accounts = database.accounts(limits);
    let (id, portfolio) = (trader.account.id, trader.portfolio.data().id);
    let mut block = pool.begin().await.unwrap();
    let lock = sqlx::query("LOCK TABLE portfolios IN ACCESS EXCLUSIVE MODE");
    lock.execute(&mut *block).await.unwrap();
    let start = Instant::now();
    let waiting = tokio::spawn({
        let accounts = accounts.clone();
        async move { accounts.read_balances(id, portfolio).await }
    });
    sleep(limits.answer / 2).await;
    relay.lose_connections();
    let unavailable = AccountError::Repository(RepositoryError::Unavailable);
    assert_eq!(waiting.await.unwrap(), Err(unavailable));
    assert_waited(start, limits.answer);
    assert_given_up(&relay, 1).await;
    block.rollback().await.unwrap();
    let balances = accounts.read_balances(id, portfolio).await;
    assert_eq!(balances, Ok(trader.portfolio.data().balances));
    database.close().await;
    h.database.close().await;
}

/// The line of the check is lost without an error and never comes back. One connection that
/// is used again and again would report a lost database for as long as TCP waits.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_check_recovers_after_a_silent_loss(pool: PgPool) {
    let (relay, database) = remote(&pool).await;
    for lost in 1..=2 {
        assert_eq!(database.ping().await, Ok(()));
        relay.lose_connections();
        let start = Instant::now();
        assert_eq!(database.ping().await, Err(DatabaseError::TimedOut));
        assert_waited(start, Duration::from_secs(2));
        let start = Instant::now();
        assert_eq!(database.ping().await, Ok(()));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_given_up(&relay, lost).await;
    }
    database.close().await;
}

/// Whoever waits for the check and gives up takes the unanswered connection along.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_abandoned_check_leaves_no_silent_connection(pool: PgPool) {
    let (relay, database) = remote(&pool).await;
    relay.lose_connections();
    let abandoned = tokio::time::timeout(Duration::from_millis(200), database.ping()).await;
    assert!(abandoned.is_err());
    assert_eq!(database.ping().await, Ok(()));
    assert_given_up(&relay, 1).await;
    database.close().await;
}

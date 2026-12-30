//! The registration with the real database, account provider, clock and IDs. What is stored
//! is always read from the tables by their owner.

use std::sync::Arc;
use std::time::{Duration, Instant};

use application::ports::{
    Background, PasswordCheck, PasswordHasher, PasswordHasherError, RepositoryError,
    UserReader as _,
};
use application::test_support::fakes::{
    FakeAccessTokens, FakeCodeHasher, FakeExecutionProvider, FakeHistoricalProvider,
    FakeInstrumentProvider, FakeLiveProvider, RecordingEmails,
};
use application::test_support::samples::catalogue;
use application::{
    ApprovedProviders, CodePorts, MarketDataMode, Providers, Registered, RegistrationError,
    RegistrationPorts, RegistrationRequest, RegistrationService,
};
use async_trait::async_trait;
use domain::{NOTICE_VERSION, Password, PasswordHash, UserId};
use infrastructure::{
    AccountLimits, Database, SystemClock, SystemSecrets, TokioBackground, UuidV7Generator,
    VirtualAccountAdapter,
};
use sqlx::PgPool;
use tokio::task::JoinSet;

use super::contracts::LIMITS;
use super::failures::Log;
use super::relay::{Line, Relay};
use super::{Access, column, run};

const ADDRESS: &str = "Asha@Example.com";

/// How many rows each table has that a registration writes to.
const ROWS: &str = "
    SELECT concat_ws(' ',
        (SELECT count(*) FROM users), (SELECT count(*) FROM accounts),
        (SELECT count(*) FROM portfolios), (SELECT count(*) FROM cash_ledger_entries),
        (SELECT count(*) FROM watchlists), (SELECT count(*) FROM auth_sessions),
        (SELECT count(*) FROM refresh_tokens), (SELECT count(*) FROM audit_log),
        (SELECT count(*) FROM email_codes))";
const NOBODY: &str = "0 0 0 0 0 0 0 0 0";
const ONE_USER: &str = "1 1 1 1 1 1 1 1 1";

/// The real one is tested without a database, and with the real server.
pub struct Constant;

#[async_trait]
impl PasswordHasher for Constant {
    async fn hash(&self, _: Password) -> Result<PasswordHash, PasswordHasherError> {
        Ok(PasswordHash::from_stored("$argon2id$constant".to_owned()))
    }

    async fn verify(
        &self,
        _: Password,
        _: Option<PasswordHash>,
    ) -> Result<PasswordCheck, PasswordHasherError> {
        Err(PasswordHasherError::Failed)
    }
}

fn service(database: &Database, limits: AccountLimits) -> RegistrationService {
    let background = Arc::new(TokioBackground::default());
    service_with(database, limits, Arc::default(), background)
}

pub fn service_with(
    database: &Database,
    limits: AccountLimits,
    emails: Arc<RecordingEmails>,
    background: Arc<dyn Background>,
) -> RegistrationService {
    let (clock, ids) = (Arc::new(SystemClock), Arc::new(UuidV7Generator));
    let accounts = Arc::new(database.accounts(limits));
    let account = VirtualAccountAdapter::new(accounts.clone(), ids.clone(), clock.clone());
    let providers = Providers {
        instruments: Arc::new(FakeInstrumentProvider::new(catalogue())),
        historical: Some(Arc::new(FakeHistoricalProvider::new(vec![]))),
        live: Some(Arc::new(FakeLiveProvider::new([]))),
        execution: Arc::new(FakeExecutionProvider::default()),
        account: Arc::new(account),
    };
    let approved = ApprovedProviders::approve(providers, MarketDataMode::Simulated, None);
    let codes = CodePorts {
        hasher: Arc::new(FakeCodeHasher),
        secrets: Arc::new(SystemSecrets),
        ids: ids.clone(),
        sender: Some(emails),
        background,
    };
    let ports = RegistrationPorts {
        transactions: accounts,
        passwords: Arc::new(Constant),
        tokens: Arc::new(FakeAccessTokens::new(clock.clone())),
        secrets: Arc::new(SystemSecrets),
        ids,
        clock,
        codes,
    };
    RegistrationService::new(&approved.ok().unwrap(), ports)
}

pub async fn register(
    service: &RegistrationService,
    email: &str,
) -> Result<Registered, RegistrationError> {
    let request = RegistrationRequest {
        email: Some(email.to_owned()),
        password: Some("a long enough secret".to_owned()),
        display_name: Some("आशा".to_owned()),
        adult_declaration: Some(true),
        notice_version: Some(NOTICE_VERSION.to_owned()),
        device_label: None,
    };
    service.register(request, "req_test").await
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_registration_is_stored_completely(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let Registered { user, tokens } = register(&service(&database, LIMITS), ADDRESS)
        .await
        .unwrap();
    assert_eq!(column(&pool, ROWS).await, [ONE_USER]);
    // Every reference leads to the same user, and all times are the same.
    let stored = "
        SELECT concat_ws(' ', u.id, u.email, u.email_verified_at IS NULL, u.display_name,
            u.password_hash, u.notice_version, a.account_kind, p.status, p.initial_capital_paise,
            p.cash_balance_paise, e.entry_type, e.amount_paise, w.name, w.position, w.is_default,
            s.expires_at - s.created_at, l.action, l.request_id)
        FROM users u JOIN accounts a ON a.user_id = u.id JOIN portfolios p ON p.account_id = a.id
        JOIN cash_ledger_entries e ON e.portfolio_id = p.id JOIN watchlists w ON w.user_id = u.id
        JOIN auth_sessions s ON s.user_id = u.id JOIN refresh_tokens t ON t.session_id = s.id
        JOIN audit_log l ON l.actor_user_id = u.id JOIN email_codes c ON c.user_id = u.id
        WHERE u.created_at = ALL (ARRAY[u.adult_declared_at, u.notice_accepted_at, a.created_at,
            w.created_at, s.created_at, t.issued_at, l.created_at, c.created_at])
            AND c.purpose = 'VERIFY_EMAIL' AND c.ended_at IS NULL";
    let expected = format!(
        "{} {ADDRESS} t आशा $argon2id$constant {NOTICE_VERSION} PAPER ACTIVE 100000000 100000000 \
         INITIAL_CREDIT 100000000 Watchlist 0 t 30 days USER_REGISTERED req_test",
        user.id
    );
    assert_eq!(column(&pool, stored).await, [expected]);

    // PostgreSQL calculates the hash of the 43 characters itself.
    let token = tokens.refresh_token.reveal();
    assert_eq!(token.len(), 43);
    let is_stored = "SELECT token_hash = sha256(convert_to($1, 'UTF8')) FROM refresh_tokens";
    let is_stored: bool = sqlx::query_scalar(is_stored)
        .bind(token)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(is_stored);

    // What the user reads later is what the answer said.
    let read = database.users().find_profile(user.id).await;
    assert_eq!(read, Ok(Some(user)));
    database.close().await;
}

/// One table after the other refuses its record. The records before it are undone, the log
/// names the step, and neither log nor error contains what the user entered.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_failure_in_any_table_leaves_nothing(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let service = service(&database, LIMITS);
    let log = Log::default();
    let guard = tracing::subscriber::set_default(log.clone());
    for table in [
        "users",
        "watchlists",
        "auth_sessions",
        "refresh_tokens",
        "email_codes",
        "audit_log",
        "accounts",
        "portfolios",
        "cash_ledger_entries",
    ] {
        let refuse = format!("ALTER TABLE {table} ADD CONSTRAINT no_{table} CHECK (id IS NULL)");
        run(&pool, &refuse).await.unwrap();
        let error = register(&service, ADDRESS).await.unwrap_err();
        assert_eq!(error, RegistrationError::Unavailable, "{table}");
        assert_eq!(column(&pool, ROWS).await, [NOBODY], "{table}");
        assert!(log.text().contains(&format!("no_{table}")), "{table}");
        let allow = format!("ALTER TABLE {table} DROP CONSTRAINT no_{table}");
        run(&pool, &allow).await.unwrap();
    }
    drop(guard);
    let text = log.text().to_lowercase();
    for private in [
        "asha",
        "आशा",
        "a long enough secret",
        "$argon2id",
        "failing row",
    ] {
        assert!(!text.contains(private), "{private}: {text}");
    }
    register(&service, ADDRESS).await.unwrap();
    assert_eq!(column(&pool, ROWS).await, [ONE_USER]);
    database.close().await;
}

/// More requests than connections, all for one address.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn of_twenty_registrations_at_once_one_is_stored(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let service = service(&database, AccountLimits::default());
    let mut tasks = JoinSet::new();
    for email in [
        "asha@example.com",
        ADDRESS,
        "ASHA@EXAMPLE.COM",
        "aSHA@example.com",
    ]
    .repeat(5)
    {
        let service = service.clone();
        tasks.spawn(async move { register(&service, email).await });
    }
    let results = tasks.join_all().await;
    let registered = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(registered, 1);
    for error in results.into_iter().filter_map(Result::err) {
        assert_eq!(error, RegistrationError::EmailTaken);
    }
    assert_eq!(column(&pool, ROWS).await, [ONE_USER]);
    database.close().await;
}

/// Somebody else registers the address and does not finish.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn waiting_for_an_address_ends_in_time(pool: PgPool) {
    let database = Access::new(&pool).connect().await;
    let service = service(&database, LIMITS);
    let mut other = pool.begin().await.unwrap();
    let insert = "INSERT INTO users VALUES (gen_random_uuid(), 'asha@example.com', NULL,
                      '$argon2id$x', NULL, now(), 'draft-1', now(), now())";
    sqlx::query(insert).execute(&mut *other).await.unwrap();
    let start = Instant::now();
    let error = register(&service, ADDRESS).await.unwrap_err();
    assert_eq!(error, RegistrationError::Unavailable);
    let waited = start.elapsed();
    let expected = LIMITS.lock..LIMITS.lock + Duration::from_secs(3);
    assert!(expected.contains(&waited), "{waited:?}");
    other.rollback().await.unwrap();
    register(&service, ADDRESS).await.unwrap();
    assert_eq!(column(&pool, ROWS).await, [ONE_USER]);
    database.close().await;
}

/// The user learns the same in both cases, and finds out by trying again.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_line_lost_during_the_commit_is_never_a_success_or_a_repetition(pool: PgPool) {
    let access = Access::new(&pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    let emails = Arc::new(RecordingEmails::default());
    let background = Arc::new(TokioBackground::default());
    let service = service_with(&database, LIMITS, emails.clone(), background);
    for (line, rows) in [(Line::LosesCommit, NOBODY), (Line::LosesAnswer, ONE_USER)] {
        relay.set(line);
        let error = register(&service, ADDRESS).await.unwrap_err();
        assert_eq!(error, RegistrationError::OutcomeUnknown, "{line:?}");
        assert_eq!(relay.line(), Line::Closed, "{line:?}");
        // Longer than a repetition would take.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(column(&pool, ROWS).await, [rows], "{line:?}");
        assert!(emails.sent().is_empty(), "{line:?}");
        relay.set(Line::Works);
    }
    let again = register(&service, ADDRESS).await.unwrap_err();
    assert_eq!(again, RegistrationError::EmailTaken);
    assert_eq!(column(&pool, ROWS).await, [ONE_USER]);
    database.close().await;
}

/// Neither the start of the transaction nor its statements reach a database that is gone.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn without_a_database_nobody_is_registered(pool: PgPool) {
    let access = Access::new(&pool);
    let relay = Relay::to(&access.port.to_string());
    let database = access.connect_at(relay.port.parse().unwrap()).await;
    let service = service(&database, LIMITS);
    relay.set(Line::Closed);
    let error = register(&service, ADDRESS).await.unwrap_err();
    assert_eq!(error, RegistrationError::Unavailable);
    let users = database.users();
    let read = users
        .find_profile(UserId::from_uuid(uuid::Uuid::nil()))
        .await;
    assert_eq!(read, Err(RepositoryError::Unavailable));
    relay.set(Line::Works);
    assert_eq!(column(&pool, ROWS).await, [NOBODY]);
    register(&service, ADDRESS).await.unwrap();
    database.close().await;
}

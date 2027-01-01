# ADR-0008: Unit of work and the account lock

| | |
|---|---|
| **Status** | Accepted by the project owner: the transaction and lock on 2026-12-24 (OQ-091), the ownership interfaces, account creation and failure rules on 2026-12-25 (OQ-095). The interfaces exist since milestone M3 of Phase 2, an in-memory adapter for tests since M4. The PostgreSQL adapter for accounts was built in M2 of Phase 3, registration in M4, the [transaction of a refresh](#the-transaction-of-a-refresh) in M5, the [transactions for codes](#the-transactions-for-email-codes) in M6, the port of the [deletion](#deleting-an-account) and the [removal of old records](#removing-old-records) in M7. Orders, trades, holdings and their services do not exist yet. |
| **Date** | 2026-12-24; corrected 2026-12-25; scope of Phase 3 confirmed 2026-12-27 (OQ-098, P3-D3 to P3-D5); details of the PostgreSQL adapter 2026-12-28 (M2-1 to M2-10, [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m2)); access to the records of a new user 2026-12-29 (M4-8); the transaction of a refresh 2026-12-30 (M5-13); the transactions for codes, and the hash that a login compared, 2026-12-30 (M6-2, M6-5, M6-15); the clean-up and the rule for audit entries 2026-12-31 (M7-5, M7-D1); the deletion of an account and its locks 2027-01-01 (OQ-102) |
| **Related** | [ARCHITECTURE §11](../ARCHITECTURE.md#11-concurrency-and-transactional-integrity) · [DATABASE_DESIGN §6](../DATABASE_DESIGN.md#6-key-transactional-patterns) · [ADR-0002](0002-provider-abstraction.md) · [ADR-0004](0004-modular-monolith.md) |

## Context
Placing an order changes rows owned by several components: the order, its events, the trade and its charges, the ledger, the holding and the portfolio. They must commit together, and only while the account row is locked. The application layer controls this but may not see SQLx types. Nothing defined how the components taking part share one transaction, or what stops code from writing without the lock.

## Decision

### Three kinds of transaction
Each use case that touches an account gets a transaction type that offers only what it needs. Sessions have [one of their own](#the-transaction-of-a-refresh), and email codes [two](#the-transactions-for-email-codes). All are port traits in `application`, and no SQL type appears in them.

| Type | Obtained from | Held by | Offers |
|---|---|---|---|
| `OrderUnitOfWork` | `OrderAccountAccess::lock_for_order` | `OrderService` | Order persistence, read-only trades and account data, a sealed settlement handle, `commit`, `rollback` |
| `AccountUnitOfWork` | `AccountManagement::lock_for_management` | The reset use case | Account data for writing, `commit`, `rollback` |
| `RegistrationUnitOfWork` | `RegistrationUnitOfWorkFactory::begin` | `RegistrationService` | Creating a new user and a new account, `commit`, `rollback` |

The first two exist only with the account already locked, so there is no unlocked state to misuse. The third has no access to existing accounts.

```rust
trait OrderUnitOfWork: Send {
    fn account_id(&self) -> AccountId;
    fn orders(&mut self) -> &mut dyn OrderRepository;
    fn trade_history(&mut self) -> &mut dyn TradeReader;
    fn account(&mut self) -> &mut dyn AccountReader;
    fn settlement(&mut self) -> SettlementAccess<'_>;
    async fn commit(self: Box<Self>) -> Result<(), CommitError>;
    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}
trait AccountUnitOfWork: Send {
    fn account_id(&self) -> AccountId;
    fn store(&mut self) -> &mut dyn AccountStore;
    async fn commit(self: Box<Self>) -> Result<(), CommitError>;
    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}
trait RegistrationUnitOfWork: Send {
    fn new_user(&mut self) -> &mut dyn NewUserStore;
    fn new_account(&mut self) -> &mut dyn NewAccountStore;
    async fn commit(self: Box<Self>) -> Result<(), CommitError>;
    async fn rollback(self: Box<Self>) -> Result<(), UnitOfWorkError>;
}

trait AccountReader: Send { /* find portfolio, active portfolio, find holding, open holdings */ }
trait AccountStore: AccountReader {
    fn portfolios(&mut self) -> &mut dyn PortfolioRepository;
    fn ledger(&mut self) -> &mut dyn LedgerRepository;
    fn holdings(&mut self) -> &mut dyn HoldingRepository;
}
trait SettlementStore: AccountStore {             // reachable only by SettlementService
    fn trades(&mut self) -> &mut dyn TradeRepository;
}
trait NewAccountStore: Send {                     // the account data exists only after its row does
    async fn insert_account(&mut self, account: NewAccount)
        -> Result<&mut dyn AccountStore, RepositoryError>;
}
trait NewUserStore: Send {                        // the same for the user (M4-8)
    async fn insert_user(&mut self, user: &NewUser)
        -> Result<&mut dyn NewUserRecords, RepositoryError>;
}
trait NewUserRecords: Send {
    async fn insert_watchlist(&mut self, watchlist: &NewWatchlist) -> Result<(), RepositoryError>;
    async fn insert_session(&mut self, session: &NewSession) -> Result<(), RepositoryError>;
    async fn record_registration(&mut self, record: &RegistrationRecord) -> Result<(), RepositoryError>;
}
```

`OrderUnitOfWork` deliberately does **not** extend `SettlementStore` or `AccountStore`, so it cannot be converted into either.

**The sealed settlement handle.** `OrderService` must pass settlement access on without being able to use it. `SettlementAccess` is a struct with a private field, defined in the `settlement` module of `application`. The method that opens it is visible only inside that module (`pub(in crate::settlement)`), so `OrderService`, although it is in the same crate, can only hand it over. What `SettlementService` gets out of it has no `commit`, `rollback` or `orders`.

### `AccountProvider` in three parts
`AccountProvider` stays one of the five provider ports, with one adapter and one setting. Its operations are grouped into three narrower traits, and each service depends only on the part it needs.

```rust
trait AccountProvider: OrderAccountAccess + AccountManagement + AccountQueries {
    fn capabilities(&self) -> AccountCapabilities;
}
trait OrderAccountAccess: Send + Sync {           // OrderService
    async fn lock_for_order(&self, id: AccountId)
        -> Result<Box<dyn OrderUnitOfWork>, AccountError>;
    async fn check_order(&self, account: &mut dyn AccountReader, check: OrderCheck)
        -> Result<FundsCheck, AccountError>;
}
trait AccountManagement: Send + Sync {            // registration and reset use cases
    async fn open_account(&self, store: &mut dyn NewAccountStore, account: NewAccount, capital: Money)
        -> Result<Portfolio, AccountError>;
    async fn lock_for_management(&self, id: AccountId)
        -> Result<Box<dyn AccountUnitOfWork>, AccountError>;
    async fn reset_portfolio(&self, store: &mut dyn AccountStore, request: ResetRequest)
        -> Result<Portfolio, AccountError>;
}
trait AccountQueries: Send + Sync {               // plain reads, no lock
    async fn get_balances(&self, account: AccountId, portfolio: PortfolioId)
        -> Result<Balances, AccountError>;
    async fn get_holdings(&self, account: AccountId, portfolio: PortfolioId)
        -> Result<Vec<Holding>, AccountError>;
}
```

The composition root builds one `Arc<dyn AccountProvider>` and passes each service only its part. A part cannot be converted back into the whole provider or into another part.

### Acquiring and releasing the lock
The account adapter gets its transactions from a persistence port that **no service receives**:

```rust
trait AccountPersistence: Send + Sync {           // given only to the account adapter
    async fn begin_for_order(&self, id: AccountId)
        -> Result<Box<dyn OrderUnitOfWork>, AccountError>;
    async fn begin_for_management(&self, id: AccountId)
        -> Result<Box<dyn AccountUnitOfWork>, AccountError>;
    async fn read_balances(&self, account: AccountId, portfolio: PortfolioId)
        -> Result<Balances, AccountError>;
    async fn read_holdings(&self, account: AccountId, portfolio: PortfolioId)
        -> Result<Vec<Holding>, AccountError>;
}
```

| Step | Call | What the PostgreSQL adapter does |
|---|---|---|
| 1 | `lock_for_order(account_id)` or `lock_for_management(account_id)`, which call the matching `begin_…` operation | Take one connection, `BEGIN` at `READ COMMITTED`, set the lock timeout for this transaction (3 s, M2-8), then `SELECT id FROM accounts WHERE id = $1 FOR UPDATE` |
| 2 | Repository calls, `SettlementService` and `AccountProvider` operations | Run on that connection only |
| 3a | `commit()` | `COMMIT`. All changes become visible and the lock is released, together. |
| 3b | `rollback()` | `ROLLBACK`. Nothing is stored and the lock is released. |

- **The locking statement reads nothing but the account row.** After waiting for a lock, PostgreSQL reads only the locked row again. A portfolio joined in the same statement would still show the balance from before the wait, and the update that was waited for would be lost. Balances are therefore read by a statement of their own, after the lock.
- **`AccountProvider` is the only way for a service to lock an account.** The persistence port runs the SQL, because a row lock belongs to a database connection, but services never see that port.
- **The caller owns the transaction it receives.** `AccountProvider` starts it and hands it over; only the caller commits or rolls back.
- **There is no unlock operation.** PostgreSQL holds the row lock until the transaction ends, so the lock can never be released before the changes are committed.
- **The wait for the lock is bounded.** When the limit passes, the caller gets `AccountBusy`, which the API reports as `503 ACCOUNT_BUSY`.
- If the lock times out, or the account does not exist, the transaction is rolled back and the caller gets `AccountBusy` or `NotFound`. No transaction is returned.
- One unit of work locks exactly one account. Units of work are not nested, and no network call is made while one is open.

### Creating an account
A new account has no row to lock, and the user must be stored in the same transaction. The registration use case therefore starts the transaction itself.

1. It calls `RegistrationUnitOfWorkFactory::begin()` and stores the user with `insert_user`. Only then does it reach the first watchlist, the session and the audit entry.
2. It calls `AccountManagement::open_account` with the borrowed `NewAccountStore`. This inserts the account row, opens the active portfolio and appends the initial ledger credit. The ledger and portfolio repositories become reachable only after the account row is inserted.
3. It commits, or rolls back. `AccountProvider` only borrows the store and can do neither.

No lock is needed: the uncommitted row is invisible to every other transaction. If `open_account` fails, the use case must roll back, and the user is undone too.

**One transaction (Confirmed 2026-12-27, P3-D4).** Registration also stores the identity, the default watchlist and the first auth session in this transaction. `RegistrationUnitOfWork` therefore has access to these records since M4 of Phase 3 (M4-8). No email is sent while the transaction is open.
- **As narrow as the access to accounts.** It can only add records of the user it has just stored. `NewUserRecords` takes no user ID, so a record cannot be given to anybody else. Nothing that already exists can be read or changed. The ownership check covers these calls.
- **`RegistrationService` gets only `AccountManagement`** and never sees the other parts of `AccountProvider`. `ApprovedProviders` hands it over inside `application`, so the composition root does not need the port.
- **Everything that can fail is prepared before the transaction:** the password hash, the IDs, the refresh token and the signed access token. After the commit, nothing is left that could fail.
- **An unknown outcome is never repeated automatically, by the server or the app (M4-10).** A registration has no idempotency key. The unique email address prevents a second user, and a new attempt by the user gives `409` if the first was stored.
- **Reading a user** goes through `UserReader`, a plain read outside every transaction that never returns the password hash.

### The transaction of a refresh
**Confirmed 2026-12-30 (M5-13).** Sessions belong to identity and reach no account, portfolio or ledger. Only a refresh has to decide between reading and writing, so only it gets an open transaction:

| Type | Obtained from | Held by | Offers |
|---|---|---|---|
| `RefreshUnitOfWork` | `SessionStore::lock_by_token` | `SessionService` | The state of one locked session and its token; `rotate`, `end_for_reuse`, `commit`, `rollback` |

- It exists only with the session already locked, and its operations name no session, so they cannot reach another one.
- `SessionStore::start` (login) and `end` (logout, ending a session) are one complete transaction each. `end` locks the caller's session and the chosen one in the order of their IDs, so two devices can end each other without a deadlock.
- `SessionStoreError` keeps "nothing was stored" and "the outcome is unknown" apart. The failure rules below apply, and nothing is ever repeated.
- **Only `LoginService` and, since M7, `UserDeletionService` can read a password hash.** The login finds it by address, through `CredentialReader`; the deletion only by the ID of its own user, through `OwnCredentialReader`. `UserReader` never returns one.
- Every statement about a chosen session also names its user.

`check:ownership` proves that these transactions offer nothing else.

**The condition for M6 is met (M6-2).** `SessionStore::start` also receives the hash that the login compared. It first locks the user with `FOR SHARE`, but only if that hash is still stored; otherwise it stores nothing. So no session of an old password outlives a reset, in either order of events.

### The transactions for email codes
**Confirmed 2026-12-30 (M6-15).** A registration stores its first code through the access to the records of a new user (M6-5). Everything else about codes goes through two types. Both exist only with the user already locked, name no user in their operations, and reach no account.

| Type | Obtained from | Held by | Offers | Cannot |
|---|---|---|---|---|
| `VerificationUnitOfWork` | `VerificationStore::lock_for_verification` | `EmailVerificationService` | The verification codes of the user; `replace_code`, `count_wrong`, `confirm_address`, `commit`, `rollback` | Change a password, end a session, touch codes for a reset |
| `ResetUnitOfWork` | `ResetStore::lock_for_reset` | `PasswordResetService` | The reset codes of the user; `replace_code`, `count_wrong`, `replace_password`, `commit`, `rollback` | Verify an address, touch verification codes |

- **`replace_password` is one operation** that also ends every session. No caller can do one without the other.
- **A transaction with an email is handed over.** The request gives the open transaction and the email to a task of the `Background` port, which commits and then sends ([ADR-0010](0010-security-policy.md#emails-in-the-background)). In Rust, the request cannot use either any more. `RegistrationUnitOfWork` can be handed over in the same way.

**Order of locks.** Each row takes them from left to right, so no two can wait for each other:

| Operation | Locks |
|---|---|
| Login | User (`FOR SHARE`) |
| Verifying, another code, `forgot` | User (`FOR NO KEY UPDATE`) |
| Reset | User (`FOR NO KEY UPDATE`), then sessions by ID |
| Refresh, logout, ending a session | Sessions by ID. Their audit entry refers to the user, which `FOR NO KEY UPDATE` allows. |
| [Deletion](#deleting-an-account) | Account, then user (`FOR NO KEY UPDATE`), then every session by ID |
| [Clean-up](#removing-old-records) | Old rows of one kind, skipping every locked one; for a session also its token and the audit entries that name it |

A deletion takes the stronger lock on the user only when it removes the row, after it has every session. Taken first, that lock would stop the audit entry of a logout, which holds a session that the deletion waits for. A reset that took it met exactly this deadlock in a test.

### Deleting an account
**Confirmed 2026-12-27 (P3-D5):** deletion is a dedicated, narrowly scoped operation. None of the transaction types can do it, and none is widened for it. It must hold the account lock, and no service may obtain through it a way to read or change other data.

**Interface, confirmed 2027-01-01 (OQ-102).** The port `UserDeletion` has one operation, `delete`. It is one complete transaction, like those of `SessionStore`, and is never repeated. It takes the user, the session of the caller, the hash that the password was compared with, an ID for the audit entry and the time. It returns only what came of it. Only the service of the deletion may receive it.

**The one exception to the account lock.** Everywhere else, a service gets the locked account from `AccountProvider`. Here, the database function `delete_user` finds the account by its user and locks it itself. No service receives the lock, the account or its ID.

**The checks and the locks each have their own order.** The checks decide the answer: the first one that fails is reported, whatever else is wrong. The locks avoid deadlocks. They alternate:

| Step | Kind | What | If it fails |
|---|---|---|---|
| 1 | Lock | The account of the user | `Unavailable` |
| 2 | Lock | The user | `Unavailable` |
| 3 | Check | The user exists | `UnknownUser` |
| 4 | Check | The user has an account | `Inconsistent` |
| 5 | Check | The hash is still the compared one | `PasswordChanged` |
| 6 | Lock | Every session of the user, by ID | `Unavailable` |
| 7 | Check | The session of the caller is one of them and live | `SessionNotLive` |
| 8 | Check | The ID of the audit entry is free | `Inconsistent` |

So a locked session delays only the answers of steps 7 and 8, and a wrong hash is reported meanwhile. A locked account or user delays every answer about that user. PostgreSQL and the in-memory fake must agree on this, also for several mistakes at once; the contract tests try every combination.

**Three errors**, because each needs another reaction:

| Error | Meaning | Stored |
|---|---|---|
| `Unavailable` | Not possible at the moment: a lock or limit, a lost connection, a deadlock, a missing right | Nothing |
| `Inconsistent` | A defect: the stored data does not fit the function, as with a user without an account or a table that the function does not know. In PostgreSQL: `P0001`, the classes 22 and 23, and an answer that the adapter does not know. Always logged, without values. | Nothing |
| `OutcomeUnknown` | The commit was not confirmed | Everything or nothing |

**Audit entries and sessions (Confirmed 2026-12-31, M7-D1).** An entry may name only a session of its own user; PostgreSQL enforces this with a foreign key. Writing such an entry therefore locks the session for a moment. **An entry that names a session is written only while the same transaction already holds that session.** Otherwise it could wait for a deletion that in turn waits for it.

### Removing old records
**Confirmed 2026-12-31 (M7-7, M7-10, M7-11, M7-D4).** The port `CleanUp` has one operation, `remove_batch`, which takes only the kind of records. Each call is one complete transaction and never repeated. The caller can pass neither a time nor an age nor a number, because PostgreSQL alone decides what is old. Only `CleanUpService` receives the port. The server starts its runs; no handler can reach it, and it holds no lock between two batches. The order, the periods and the schedule are in [ADR-0010](0010-security-policy.md#removing-old-records).

### Failure rules
1. **A repository error makes the transaction uncommittable.** After any repository operation fails, `commit` must return `RolledBack` and store nothing, even if the caller ignored the error. This is needed because PostgreSQL answers `COMMIT` on a failed transaction by rolling back without reporting an error.
2. **Every ending other than a commit rolls back and releases the lock:** an error, an early return, a panic, a cancelled request or a dropped object. Known failure paths call `rollback()` and wait for it. For the rest, the adapter must guarantee that a connection with an unfinished transaction is never reused: it is rolled back first, or closed, which makes PostgreSQL roll back. A database-side limit on idle transactions is the last resort if the process hangs.
3. **A lock timeout returns `AccountBusy`**, already rolled back.
4. **`commit` reports two different failures.** `CommitError::RolledBack` means nothing was stored. `CommitError::OutcomeUnknown` means the connection failed during `COMMIT` and the result is not known. The second is never retried automatically; the client retries with the same idempotency key ([ARCHITECTURE §11.4](../ARCHITECTURE.md#114-idempotency-mvp-required)). The PostgreSQL adapter returns:

   | What happens at `commit` | Result |
   |---|---|
   | An operation failed before, or was not waited for to its end | `RolledBack`; `COMMIT` is not even sent |
   | PostgreSQL reports a broken constraint or a conflict with another transaction (SQLSTATE classes 23 and 40) | `RolledBack` |
   | Anything else: the line or the session is lost, or no answer arrives within 12 s | `OutcomeUnknown`. The session may have ended after the data was stored and before the answer was sent. |
5. **An unknown execution outcome is never turned into a rejected order.** `ExecutionError::OutcomeUnknown` rolls the transaction back, so no order is stored. Only `ExecutionError::NotExecuted` may become a `REJECTED` order.
6. **All financial changes and the order's transition to `FILLED` commit together** in one `commit` call. If settlement fails, `OrderService` must roll back.
7. **Nothing survives the transaction.** Repositories and the settlement handle are borrowed from it, and `commit` and `rollback` consume it. Using one afterwards does not compile.

### What the repositories refuse
Approved with the M4 plan on 2026-12-25. Every adapter reports these cases the same way:

| Case | Result |
|---|---|
| Reading a record of another account | As if it did not exist: `None`, an empty list or `NotFound`. The caller cannot learn that it exists. |
| Writing a record of another account | `WrongAccount` |
| A new record whose ID or unique key is in use: an idempotency key, a user's second account, a second active portfolio, a second initial credit of a portfolio (M2-4) | `Duplicate` |
| A new record that refers to an unknown user, portfolio, listing, order or trade | `MissingReference` |
| Changing something final: an archived portfolio and everything in it, a filled or rejected order, a closing price that is already set, the initial capital and creation time of a portfolio (M2-10) | `NotWritable` |
| Changing a record that does not exist | `NotFound` |
| Saving a portfolio whose stored version is not the expected one | `VersionConflict` |
| An operation whose table does not exist yet (M2-1) | `Unsupported`, never an empty answer: "no order with this key" would permit a second execution |

All of them make the transaction uncommittable (failure rule 1).

### Settlement
An application-level **`SettlementService`** coordinates settlement. `AccountProvider` does not write trades and has no `settle` operation.

`OrderService` owns the unit of work it received from `lock_for_order` and alone decides how it ends. It passes `SettlementAccess` to `SettlementService`, which:
1. calculates and validates the settlement with pure domain functions, before writing anything;
2. stores the trade with its seven charges through `TradeRepository`;
3. stores the matching ledger entries through `LedgerRepository`, after the trade because they refer to it;
4. updates the holding and the portfolio through their repositories.

### Who can reach what

| Capability | `OrderService` | `SettlementService` | `AccountProvider` |
|---|---|---|---|
| `OrderRepository` | **Read and write** | None | None |
| `TradeRepository` (write) | None | **Only writer** | None |
| `TradeReader` | Read | None | None |
| `AccountReader` | Read | Read | Read |
| Ledger, holding and portfolio repositories (write) | None in an order transaction | Write, for trades | Write, for opening and reset |
| Commit | **Yes** | None | None on a borrowed store |

| Repository | Tables (module) | Written by |
|---|---|---|
| `OrderRepository` | `orders`, `order_events` (`trading`) | `OrderService` |
| `TradeRepository` | `trades`, `trade_charges` (`trading`) | `SettlementService` only |
| `LedgerRepository` | `cash_ledger_entries` (`accounts`) | `SettlementService` for trades; `AccountProvider` for the initial credit |
| `HoldingRepository` | `holdings` (`accounts`) | `SettlementService` for trades; `AccountProvider` for closing quotes at a reset |
| `PortfolioRepository` | `portfolios` (`accounts`) | `SettlementService` for balances and totals; `AccountProvider` for opening and archiving |

**Enforced by the compiler**
- `OrderService`, given `OrderAccountAccess`, cannot obtain an `AccountUnitOfWork`, open an account or reset a portfolio.
- `OrderService` cannot write trades, the ledger, holdings or portfolios through its transaction, and cannot open the settlement handle.
- `SettlementService` cannot commit, roll back or reach orders through the handle it receives. Nothing outside its module can open that handle, the account adapter included.
- `AccountProvider` cannot reach orders, trades or `commit` through the `AccountReader`, `AccountStore` or `NewAccountStore` it borrows.
- No access to an existing account's data for writing without its lock, and none to a new account's data before its row is inserted.
- No use of a repository, and no second commit, after the transaction has ended.

- The deletion cannot find a hash by address, start a session, lock an account or remove old records. Login and clean-up cannot delete a user, and the login finds no hash by user.
- Registration cannot store a record of a user before the user, or for another user, and cannot reach an existing account.

**Not enforced by the compiler; kept by tests and review**
- **What each constructor asks for.** `OrderService` must take `OrderAccountAccess`, never `AccountManagement`, `AccountProvider` or `AccountPersistence`. Adding one of those is a visible change to its constructor and to the composition root. From Phase 7 the ownership check also covers the real services.
- `AccountPersistence` goes only to the account adapter.
- `into_store` keeps its visibility, and `OrderUnitOfWork` and `OrderAccountAccess` keep extending nothing. The ownership check fails if one of these is widened.
- `lock_for_order` and `lock_for_management` pass a whole transaction through the account adapter. It must hand it over unused.
- Persistence adapters roll back on drop and refuse to commit after an error (contract tests).
- `OrderService` rolls back when settlement fails, and registration when `open_account` fails (service tests).
- Both `SettlementService` and `AccountProvider` can call every operation of the three account repositories. Which of them uses which operation is a rule.

**Other rules**
- **Order events have no repository of their own.** `OrderRepository` has no operation that changes a status without also writing the event, so an order cannot change without its audit record.
- **A trade and its seven charges are one record** and are written by one call.
- `TradeRepository` and `LedgerRepository` have no update or delete operation.
- `ExecutionProvider` never receives the unit of work. It prices an order and performs no I/O.
- `get_balances` and `get_holdings` are plain reads without a lock. They must not be used to decide whether an order may proceed; `check_order` does that, using the `AccountReader` of the locked transaction.

**The ownership check.** `npm run check:ownership` copies the `application` crate, adds stand-ins with the dependencies each use case will have, and inserts every forbidden call. Each must be refused with the expected compiler error at its own line, and the unchanged stand-ins must compile. The calls are checked twice: in a normal build, and with the `test-support` feature described below. It proves what the interfaces allow, not how adapters behave.

### What the tests prove
Since M4 of Phase 2, `application` contains fakes and contract tests behind the Cargo feature `test-support`. Only dev-dependencies may enable it (`npm run check:crates`), so neither is part of the server. The contract tests must write trades as `SettlementService` will. They use a function in the `settlement` module that opens the handle, is private to the crate and does not exist in a normal build; the ownership check verifies this.

| Promise | In-memory fake (Phase 2) | PostgreSQL 18 (M2 of Phase 3) |
|---|---|---|
| The interfaces can be implemented, and the contract tests can be passed | Shown | Shown for accounts; orders, trades and holdings follow in Phase 7 |
| The contract tests detect a broken adapter | Shown once, in the review of M4, with deliberately broken adapters. They are not in the repository, and CI does not repeat this. | Shown once, in the review of M2, with nine deliberate faults |
| One transaction per account at a time, a bounded wait, no overdraw, no lost update | Shown for a Tokio lock | Shown with up to five connections of one server competing for one row, and with two separate connection pools in place of two servers |
| Nothing is visible before the commit | Shown for a private copy of the data | Shown |
| All or nothing; no commit after an error | Shown for replacing the data in one step | Shown for a failure at each step of opening an account |
| A dropped, cancelled or panicking caller rolls back and releases the lock | Shown for dropping a Rust value | Shown, also for a session that PostgreSQL ends and for a line that goes silent |
| `OutcomeUnknown` is reported and can be resolved by the idempotency key | Shown by choosing the outcome in the test | Reported if the line fails before or after `COMMIT` reaches PostgreSQL. Resolving it needs orders (Phase 7). |

The PostgreSQL adapter runs the account part of the contract tests since Phase 3 and will run the trading part in Phase 7. Some cases of the account part also need a reset or an order check and wait for Phase 7; they are listed below. Lost connections cannot be caused in a portable way, so the adapter has tests of its own for them: a relay between the adapter and PostgreSQL cuts the line, and the tables are then read over another connection.

**One approved case was changed (M2-4).** `the_ledger_adds_up_and_refuses_duplicates` appended several initial credits to one portfolio. PostgreSQL permits one, and the case now expects `Duplicate` for the second. The sum over several entries stays covered by the trading cases.

Every case has a time limit, provided that the adapter's test runs it through `contracts::in_time`. An adapter that never releases a lock, or waits for one forever, then fails its tests instead of blocking them. The limit cannot interrupt code that blocks a whole thread.

### Contract tests in Phase 3 and Phase 7
Confirmed 2026-12-27 (OQ-098, option A). Phase 3 creates no table of Phase 7, so the PostgreSQL adapter runs only the cases that need none: 31 of 60. The division follows from what each case uses.

| Suite | Phase 3 | Waits for Phase 7 |
|---|---|---|
| `account_persistence_contract` | All 26 cases, one of them added in M2 (M2-10). Those that lock for an order only start and end the transaction. | – |
| `account_provider_contract` | 5 of 11: `capabilities_describe_a_paper_account`, `opening_stores_a_funded_portfolio_once_committed`, `a_failed_opening_leaves_nothing`, `locks_are_exclusive_and_owned_by_the_caller`, `queries_need_a_portfolio_of_the_account` | 6, because they need a reset or an order check: `a_reset_archives_the_portfolio_and_opens_another`, `a_repeated_reset_changes_nothing`, `a_reset_is_not_committed_by_the_provider`, `a_check_compares_the_locked_cash`, `a_check_reserves_nothing`, `a_check_needs_the_active_portfolio_of_the_account` |
| `account_holdings_contract` | – | All 4 |
| `trading_persistence_contract` | – | All 19 |

- The in-memory fakes keep running every case.
- **Registration has a suite of its own since M4,** `user_registration_contract`. All its cases run on the in-memory fake and on PostgreSQL. The same is true of `session_persistence_contract` since M5, of `code_persistence_contract` since M6, and of `user_deletion_contract` and `clean_up_contract` since M7. `background_contract` runs on the fake and on the adapter of the server; it needs no database.
- **The provider is partly available (P3-D3).** Opening, locking and reading balances work. `portfolio_reset` is `false`. Order checks, holdings and reset are refused without changing anything. `unavailable_contract` is meant for providers that do nothing, so it no longer fits the `virtual` adapter; tests of its own check each refusal.
- A postponed case is left out by name in one visible list, `backend/crates/infrastructure/tests/postponed/mod.rs`, with Phase 7 as the reason. A test proves that each case either runs or is in the list. It is never skipped silently, and Phase 7 is not complete while the list has an entry.
- A repository whose table does not exist yet returns `RepositoryError::Unsupported`, and the provider `AccountError::Unsupported` (M2-1).

### No circular dependencies

```text
OrderService ──> OrderAccountAccess, SettlementService, ExecutionProvider, QuoteSource
SettlementService ──> SettlementStore (through SettlementAccess), domain rules
Reset use case ──> AccountManagement, AccountQueries, QuoteSource
RegistrationService ──> RegistrationUnitOfWorkFactory, AccountManagement, Background
LoginService ──> CredentialReader, SessionStore
UserDeletionService ──> LoginService (its password check), OwnCredentialReader, UserDeletion
CleanUpService ──> CleanUp
EmailVerificationService ──> VerificationStore, Background
PasswordResetService ──> ResetStore, Background
SessionService ──> SessionStore, SessionReader
Account adapter (virtual) ──> AccountPersistence
Persistence adapter (PostgreSQL, or the in-memory fake) ──> implements AccountPersistence,
                          RegistrationUnitOfWorkFactory, the units of work and the repositories
```

Services also receive `Clock` and `IdGenerator` where they need them.

`SettlementService` knows neither `OrderService` nor `ExecutionProvider`. `AccountProvider` knows none of the services. All of this is inside `application`, except the adapters, so no crate dependency changes.

### Scope by phase
Phase 2 defines the traits (M3), then an in-memory fake with its own lock and rollback, and the contract tests (M4). The PostgreSQL adapter and SQLx come in Phase 3, with registration. Orders, trades, holdings, order checks and portfolio reset are implemented in Phase 7. Until then, those operations are refused and their tables do not exist (OQ-098).

## Consequences
**Positive**
- Writing financial data without the lock, looking up an idempotency key too early, or using the wrong transaction does not compile.
- `OrderService` can start settlement but cannot perform it, and `SettlementService` can perform it but cannot commit it.
- Portfolio reset and order checks use only repository traits, so the account rules can be tested with the in-memory fake.
- The virtual account adapter names no persistence type. The same adapter runs on PostgreSQL and on the in-memory fake.

**Negative**
- More traits than a single wide unit of work: three transaction types, three parts of `AccountProvider` and one persistence port.
- `lock_for_order` in the virtual adapter does little more than call the persistence port.
- `SettlementService` writes tables of two modules. It is the only component that may ([ADR-0004](0004-modular-monolith.md)).
- The traits were designed before their SQLx adapter existed. M2 of Phase 3 implemented the account part without changing a trait or an ownership rule; the trading part is still unproven.
- **A busy account can use up the connections for transactions.** Every transaction that waits for a lock holds one of 6 connections for up to 3 s. Since M4, reads and the database check of `/ready` have connections of their own ([ADR-0009](0009-postgresql-startup-migrations-and-roles.md#connections)), so only other transactions are affected. Until Phase 7, only a deletion locks an account. The plan of Phase 7 must add a limit for each account.
- **PostgreSQL does not check that the cash equals the sum of the ledger.** Tests do. Whether the database should is OQ-104, for the plan of Phase 7. A deletion removes the ledger and its portfolio in one transaction. A check at the commit must accept a portfolio that no longer exists.

## Alternatives considered
- **One locked unit of work that extends `SettlementStore`:** proposed on 2026-12-24 and rejected by the owner. It gave `OrderService` the trade repository.
- **`lock_account` and `create_account` on a general `UnitOfWork` as well as on `AccountProvider`:** any service holding a unit of work could then lock or create an account without going through `AccountProvider`. Removed at the owner's request.
- **A general `UnitOfWork: Any` that the account adapter converts back to its concrete type:** proposed on 2026-12-25 and replaced the same day. A wrong pairing was found only at run time, and the account adapter had to know the persistence type, so the fake would have needed its own copy of the locking code.
- **Generic parameters or associated types instead of trait objects:** also type-safe, but the type parameter would spread to every service and to the composition root, against the approved `Arc<dyn Port>` rule.
- **A separate lock token passed beside the transaction:** allows a token from one transaction to be used with another. Rejected.
- **A closure (`run(|tx| …)`):** guarantees the ending, but is awkward with async trait objects and hides the difference between a business rejection, which commits, and an error, which rolls back. Rejected.
- **Passing the SQLx transaction itself:** leaks infrastructure into `application`. Rejected.
- **Letting `AccountProvider.settle` write trades:** proposed first and rejected by the owner. It gave an account component ownership of trading records.
- **Letting `AccountProvider` open and commit its own transaction:** the order and its settlement could then commit separately. Still rejected. In the current design `AccountProvider` starts the order transaction but hands it to `OrderService`, which alone can end it, so there is still only one.

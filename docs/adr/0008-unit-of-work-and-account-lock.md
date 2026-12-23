# ADR-0008: Unit of work and the account lock

| | |
|---|---|
| **Status** | Accepted by the project owner on 2026-12-24 (OQ-091). The settlement design below follows the owner's correction; its details are presented for review before milestone M3, and nothing is implemented yet. |
| **Date** | 2026-12-24 |
| **Related** | [ARCHITECTURE §11](../ARCHITECTURE.md#11-concurrency-and-transactional-integrity) · [DATABASE_DESIGN §6](../DATABASE_DESIGN.md#6-key-transactional-patterns) · [ADR-0002](0002-provider-abstraction.md) · [ADR-0004](0004-modular-monolith.md) |

## Context
Placing an order changes rows owned by several components: the order, its events, the trade and its charges, the ledger, the holding and the portfolio. They must commit together, and only while the account row is locked. The application layer controls this but may not see SQLx types. Nothing defined how the components taking part share one transaction, or what stops code from writing without the lock.

## Decision

### Two states, two types
Both are port traits in `application`. No SQL type appears in them.

| Type | Obtained from | Offers |
|---|---|---|
| `UnitOfWork` | `UnitOfWorkFactory::begin()` | `lock_account`, `create_account`, `rollback`. **No financial repositories.** |
| `LockedUnitOfWork` | Only from `lock_account` or `create_account`, which **consume** the `UnitOfWork` | The locked account's ID, the five financial repositories, `commit`, `rollback` |

The locked account is therefore not a separate token that could be kept too long or used with another transaction. It is the transaction itself, in its locked state. Code that has not taken the lock has no repository to write with, so the mistake does not compile.

### Acquiring and releasing the lock

| Step | Call | What the PostgreSQL adapter will do (Phase 3) |
|---|---|---|
| 1 | `begin()` | Take one connection and `BEGIN` at `READ COMMITTED` |
| 2 | `lock_account(account_id)` | On the **same connection**, in the same transaction: set the lock timeout for this transaction (Proposed 3 s), then `SELECT … FROM accounts WHERE id = $1 FOR UPDATE` |
| 3 | Repository calls, `SettlementService`, `AccountProvider` operations | Run on that connection only |
| 4a | `commit()` | `COMMIT`. All changes become visible and the lock is released, together. |
| 4b | `rollback()` | `ROLLBACK`. Nothing is stored and the lock is released. |

- **There is no unlock operation.** PostgreSQL holds the row lock until the transaction ends, so the lock can never be released before the changes are committed.
- `commit` and `rollback` consume the value, so nothing can be written afterwards.
- **Every other ending rolls back.** An error, an early return, a panic, a cancelled request or a dropped object must never leave a transaction open or a lock held. Known failure paths call `rollback()` and wait for it. For the rest, the adapter must guarantee that a connection with an unfinished transaction is never reused: it is rolled back first, or closed, which makes PostgreSQL roll back. A database-side limit on idle transactions is the last resort if the process hangs.
- **Repositories cannot outlive the transaction.** They are borrowed from the `LockedUnitOfWork`, and `commit` and `rollback` consume it. Keeping a repository afterwards does not compile (checked by compile-fail tests in M4).
- **The wait for the lock is bounded.** When the limit passes, the caller gets the controlled error `AccountBusy`, which the API reports as `503 ACCOUNT_BUSY`.
- If the lock times out, or the account does not exist, the transaction is rolled back and the caller gets `AccountBusy` or `NotFound`. No locked value is returned.
- If the connection fails during `COMMIT`, the result is `CommitOutcomeUnknown`. It is never retried automatically; the client retries with the same idempotency key ([ARCHITECTURE §11.4](../ARCHITECTURE.md#114-idempotency-mvp-required)).
- One unit of work locks exactly one account. Units of work are not nested, and no network call is made while one is open.

**New accounts.** Registration has no row to lock yet. `create_account` inserts it and returns the locked state. This is safe because the uncommitted row is invisible to every other transaction, and its creator holds it until commit.

### Settlement
An application-level **`SettlementService`** coordinates settlement. `AccountProvider` does not write trades and has no `settle` operation.

Within one locked unit of work it:
1. works on the account locked through the account-provider and unit-of-work mechanism;
2. calculates and validates the settlement with pure domain functions, before writing anything;
3. stores the trade with its seven charges through `TradeRepository`;
4. stores the matching ledger entries through `LedgerRepository`;
5. updates the holding and the portfolio through their repositories;
6. leaves nothing behind on failure: everything commits together or is rolled back together.

**Order of writes.** The trade comes before the ledger entries, because they refer to it.

**One transaction, one ending (for review before M3).** The order row, its idempotency key and its events must commit with the settlement. `OrderService` therefore opens the unit of work, and `SettlementService` borrows the locked state. If settlement fails, its error reaches `OrderService`, which must roll back; since the borrowed state cannot be committed by `SettlementService`, a half-finished settlement can never be committed by it.

### Who writes what

| Repository | Tables (module) | Written by |
|---|---|---|
| `OrderRepository` | `orders`, `order_events` (`trading`) | `OrderService` |
| `TradeRepository` | `trades`, `trade_charges` (`trading`) | `SettlementService` only |
| `LedgerRepository` | `cash_ledger_entries` (`accounts`) | `SettlementService` for trades; `AccountProvider` for the initial credit |
| `HoldingRepository` | `holdings` (`accounts`) | `SettlementService` for trades; `AccountProvider` for closing quotes at a reset |
| `PortfolioRepository` | `portfolios` (`accounts`) | `SettlementService` for balances and totals; `AccountProvider` for opening and archiving |

- **`AccountProvider`** is responsible for the account itself: opening it, locking it, resetting its portfolio, checking funds and holdings, and reading balances and holdings. It never touches `TradeRepository` or `OrderRepository`.
- **Order events have no repository of their own.** `OrderRepository` has no operation that changes a status without also writing the event, so an order cannot change without its audit record.
- **A trade and its seven charges are one record** and are written by one call.
- `TradeRepository` and `LedgerRepository` can add and read, but not update or delete.
- `ExecutionProvider` never receives the unit of work. It prices an order and performs no I/O.
- `get_balances` and `get_holdings` are plain reads without a lock. They must not be used to decide whether an order may proceed.

### No circular dependencies

```text
OrderService ──> SettlementService ──> repositories (from the locked unit of work), domain rules
     │
     ├──> AccountProvider ──> repositories (from the locked unit of work)
     └──> ExecutionProvider, QuoteSource
```

`SettlementService` knows neither `OrderService` nor `ExecutionProvider`. `AccountProvider` knows none of the services. All of this is inside `application`, except the adapters, so no crate dependency changes.

### Scope by phase
Phase 2 defines the traits, an in-memory fake with real locking and rollback, and tests. The PostgreSQL adapter and SQLx come in Phase 3, with registration. Orders, trades and holdings are implemented in Phase 7.

## Consequences
**Positive**
- Writing financial data without the lock, looking up an idempotency key too early, or using the wrong transaction does not compile.
- The virtual account adapter needs no SQL for its writes, so it can be tested with the in-memory fake.

**Negative**
- All financial writes must pass through one object, which makes the trait fairly wide.
- `SettlementService` writes tables of two modules. It is the only component that may ([ADR-0004](0004-modular-monolith.md)).
- The trait is designed before its SQLx adapter exists. Phase 3 may show that details need changing; that would amend this ADR.

## Alternatives considered
- **A separate lock token passed beside the transaction:** allows a token from one transaction to be used with another. Rejected.
- **A closure (`run(|tx| …)`):** guarantees the ending, but is awkward with async trait objects and hides the difference between a business rejection, which commits, and an error, which rolls back. Rejected.
- **Passing the SQLx transaction itself:** leaks infrastructure into `application`. Rejected.
- **Letting `AccountProvider.settle` write trades:** proposed first and rejected by the owner. It gave an account component ownership of trading records.
- **Letting `AccountProvider` open its own transaction:** the order and its settlement could then commit separately. Rejected.

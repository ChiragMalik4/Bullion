# ADR-0003: PostgreSQL as the single system of record

| | |
|---|---|
| **Status** | Accepted (PostgreSQL confirmed by the project owner; schema Proposed) |
| **Date** | 2026-12-18; financial types updated 2026-12-23 by ADR-0005; startup, migrations and roles added 2026-12-27 by [ADR-0009](0009-postgresql-startup-migrations-and-roles.md) |
| **Related** | [DATABASE_DESIGN](../DATABASE_DESIGN.md) · [ARCHITECTURE §11, §15](../ARCHITECTURE.md#11-concurrency-and-transactional-integrity) |

## Context
Bullion needs ACID transactions spanning orders, trades, the cash ledger and holdings; row-level locking to prevent overdraw; exact financial arithmetic; constraints as defence in depth; and moderate time-series storage for candles (about 1 M rows). The Rust stack uses SQLx.

## Decision
- PostgreSQL is the single system of record for all durable state.
- Monetary amounts and share prices use `BIGINT` whole paise; rates and ratios use `NUMERIC` ([ADR-0005](0005-integer-paise.md)). Floating-point types are forbidden for financial data.
- Money-moving operations run in single transactions with `SELECT … FOR UPDATE` on the account row; invariants are backed by `CHECK`, `UNIQUE` and foreign-key constraints.
- Timestamps are `timestamptz` in UTC.
- SQLx compile-time-checked queries, with committed offline metadata and a CI check against a migrated Postgres service.
- Candles are stored in a plain table with a composite primary key; TimescaleDB is not adopted until measured volume requires it. Ticks are not persisted initially.
- Redis is not used as a system of record; it may be added later only as a cache or pub/sub layer (an ADR is required).

## Consequences
**Positive**
- One durable store; strong integrity guarantees; simple operations and backups.
- Integer columns, `CHECK` constraints and transactions keep amounts exact end to end.

**Negative**
- SQLx compile-time checks add a CI and developer-workflow step (`cargo sqlx prepare`).
- Very high tick or candle volumes would eventually need partitioning or TimescaleDB.

## Alternatives considered
- **A time-series database for market data plus Postgres for trading:** an unnecessary second datastore at this scale. Rejected for now.
- **SQLite:** weaker concurrency and locking semantics for the overdraw-prevention design; differs from the deployment target. Rejected.
- **An ORM (SeaORM, Diesel):** the confirmed stack is SQLx; raw SQL keeps locking and constraint behaviour explicit. Not adopted.

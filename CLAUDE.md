# CLAUDE.md — Instructions for Claude Code sessions in this repository

## Current phase

**Phase 3 — database and authentication. In progress, one milestone at a time.** The project owner approved Phase 0 on 2026-12-23, Phase 1 on 2026-12-24 and Phase 2 on 2026-12-26. Of Phase 3, M1 (database foundation), M2 (accounts on PostgreSQL), M3 (security building blocks), M4 (registration and `/me`), M5 (login and sessions) and M6 (email codes and password reset) are merged. M7 (account deletion and clean-up) is implemented; its final verification (step 7) and the owner's approval are outstanding. M8 is not authorised.

- No new phase or milestone may start without the explicit approval of the project owner. The gate questions of Phase 3, the decisions P3-D1 to P3-D11 and the details M1-1 to M1-10, M2-1 to M2-10, M3-1 to M3-11, M4-0 to M4-10, M5-1 to M5-14, M6-1 to M6-15, M7-1 to M7-14 and M7-D1 to M7-D8 are Confirmed ([docs/OPEN_QUESTIONS.md](docs/OPEN_QUESTIONS.md#g-technical-decisions-for-phase-3), section G), and the owner approved the sequence of the eight milestones and the plan of M1 on 2026-12-27, the plans of M2 and M3 on 2026-12-28, the plan of M4 on 2026-12-29, the plans of M5 and M6 on 2026-12-30 and the plan of M7 on 2026-12-31 ([docs/DEVELOPMENT_ROADMAP.md](docs/DEVELOPMENT_ROADMAP.md#milestones-of-phase-3)). That approves no other milestone: the plan of M8 needs its own review and explicit approval first.
- All future phases must be developed through individually planned and approved milestones, one at a time. Each milestone follows planning, review, approval, implementation, source review, pull request, CI validation and merge before proceeding to the next milestone.
- The transaction and repository ownership rules are in [ADR-0008](docs/adr/0008-unit-of-work-and-account-lock.md) (OQ-095); do not widen them without approval.
- Do **not** start M8 or a later phase. In particular: no removal of unverified accounts (OQ-108) or of audit entries (OQ-042), no real email service, no watchlist endpoints, no table or right beyond those of M1 to M7, no instrument master or real company listings, no market simulation, no trading implementation.
- The owner approves each phase and decides when the next one starts. Do not mark a phase as approved yourself.
- If a task seems to require work from a later phase, stop and ask.

## What Bullion is

An Android-first mobile app for tracking the Indian equity market (NSE and BSE) and paper trading with ₹10,00,000 of virtual capital. It covers 50 real companies, some listed on both exchanges, with simulated quotes, depth, history and execution. It is a portfolio and educational project: **not** an exchange, broker or adviser, and no real money is ever involved. Start with [docs/PROJECT_BRIEF.md](docs/PROJECT_BRIEF.md).

## Stack (confirmed unless noted)

- Mobile: React Native, Expo, TypeScript (strict), Expo Router.
- Backend: Rust, Axum, Tokio, SQLx, Serde.
- Database: PostgreSQL.
- WebSockets.
- Monorepo: npm Workspaces (JavaScript/TypeScript) and Cargo (Rust).
- Docker for local infrastructure, especially PostgreSQL; GitHub Actions for CI. Do not claim that workflows, containers or tests exist before they do.
- Licence: MIT.

Redis and TimescaleDB are optional and only allowed when justified by an ADR. Do not add any other technology or significant library without stating why and getting approval.

## Architecture rules (non-negotiable)

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before writing backend code.

1. **Hexagonal layers:** domain (pure) ← application (services + port traits) ← infrastructure (adapters) / interface (Axum, WebSocket). Dependencies point inward. The domain never imports Tokio, Axum, SQLx or adapters, and never reads the wall clock or randomness directly. The backend has exactly six crates: `domain`, `application`, `simulator`, `infrastructure`, `api`, `server`, with the dependencies listed in [ARCHITECTURE §16](docs/ARCHITECTURE.md#16-repository-layout-confirmed-oq-060). Do not add a crate without approval.
2. **Mandatory provider abstraction:** all market data and execution go through the five ports: `InstrumentProvider`, `HistoricalDataProvider`, `LiveMarketDataProvider`, `ExecutionProvider`, `AccountProvider`. Services depend on traits (`Arc<dyn Port>`); only the composition root names concrete adapters. Adapters are selected by the `*_PROVIDER` environment variables, and only `backend/crates/server/src/composition.rs` constructs them. Never add another way to make `ApprovedProviders`, never make a fake selectable, and give the `api` crate services, never ports.
3. **Canonical models only** above the adapter layer. Normalise vendor symbols, IDs, timestamps, errors and payloads inside adapters. Vendor identifiers live only in `provider_instrument_mappings`.
4. **Internal UUIDs** for every company, security and instrument. A **company** (business) has **securities** (share classes, by ISIN), which have **listings** (each one instrument). Users trade instruments and hold securities: holdings use `security_id`, while orders and trades keep `instrument_id`.
5. **Provenance** (`source_type`, `is_simulated`, `provider`, `as_of`, `freshness`) on every market-data and execution payload. Never present simulated data as real. Never combine real and simulated market data. The central data-mode policy decides which provider combinations may run ([ARCHITECTURE §7.5](docs/ARCHITECTURE.md#75-data-mode-policy)); do not scatter such checks through adapters, and add no override (OQ-075).
6. **The mobile app talks only to the Bullion backend.** No vendor calls, no secrets, no provider credentials and no JWT private key in the app.
7. **Paper only:** `account_kind = 'PAPER'`. Never write code that could move real money or place real orders.
8. Historical and live simulation share one simulator core and state; never seed the live engine independently.
9. The five provider interfaces are independently replaceable. No adapter may depend on, or know about, which others are configured. Paper execution and virtual accounts are Bullion-owned and must not depend on which one is configured. Real brokerage is a separate bounded context; never present it as an environment-variable change.
10. A market-data provider swap must touch only the adapter, the composition root, config, mappings and tests. If you find yourself changing services, the API or the app to swap a provider, stop and flag it.

## Financial data rules

- **Store monetary amounts and share prices as whole paise** in `BIGINT` columns ending in `_paise`; in Rust use the checked `Money` and `Price` integer types ([ADR-0005](docs/adr/0005-integer-paise.md)). **Never use `f32`/`f64` (Rust) or JavaScript `number` arithmetic for them.** `Decimal` is only for rates, ratios and intermediate results. JSON: decimal rupee **strings**. The app shows rupees, never paise. The only place floating point is allowed is internal state inside the `simulator` crate; prices leave it as whole paise (OQ-088).
- Round only at the points listed in [DATABASE_DESIGN §2.3](docs/DATABASE_DESIGN.md#23-rounding-rules), always with an explicit mode. Store total cost, never a rounded average.
- Cash changes only through append-only ledger entries; `portfolios.cash_balance_paise` must equal the portfolio's ledger sum.
- Order placement runs in one transaction that locks the account row first (`FOR UPDATE`), then looks up the idempotency key, then checks funds, and makes no network calls inside the transaction. Never rely on an idempotency lookup made before the lock.
- Charges come from a versioned charge schedule. Never hardcode a rate, and never present an unverified rate as real. Every trade stores all seven components and the schedule version, and is never recalculated with a newer one.
- P&L follows the formulas in [docs/API_SPECIFICATION.md §5.8](docs/API_SPECIFICATION.md#58-holdings-and-portfolio); its worked example must be a test.
- Trading data belongs to a **portfolio**. Reset archives the active portfolio and opens a new one; it deletes nothing, and archived portfolios stay readable, but never writable, in Portfolio History. Account deletion deletes everything. Never confuse the two ([ADR-0007](docs/adr/0007-portfolio-reset-and-account-deletion.md)).
- Placing an order requires a verified email.
- Trading follows the official NSE and BSE holiday calendars; prices do not move on holidays.
- `POST /orders` requires an `Idempotency-Key`; respect the `(account_id, client_order_id)` uniqueness.
- Order state changes go through the domain state machine and write `order_events`.
- Store timestamps in UTC (`timestamptz`); convert to IST (Asia/Kolkata) only for display or for exchange-calendar logic.

## Coding conventions

- Only the `Clock` and `IdGenerator` adapters may read the clock or make IDs; `backend/clippy.toml` refuses it elsewhere. The one exception is the clean-up, where the clock of PostgreSQL decides (M7-11).
- Rust: `rustfmt`; `clippy` with warnings denied; `thiserror` for typed errors in the libraries; no `unwrap()`/`expect()` outside tests and startup; no `unsafe`.
- TypeScript: `strict`; no `any` without justification; ESLint + Prettier; API types come from `@bullion/contracts` (`import type`), not hand-written duplicates.
- Contracts: never edit `contracts/openapi.json` or `contracts/generated/` by hand; run `npm run contracts:generate`. The rules are in [API_SPECIFICATION §2.1](docs/API_SPECIFICATION.md#21-rules-of-the-rest-contract-confirmed-2026-12-26-oq-097).
- Naming: the glossary in ARCHITECTURE §2 (company, security, listing, instrument, trade vs tick, virtual account vs user).
- API: follow [docs/API_SPECIFICATION.md](docs/API_SPECIFICATION.md): RFC 9457 errors with stable `code`s, cursor pagination, `snake_case`, `/api/v1`.
- No secrets in code, logs, tests or fixtures. Use `.env.example` for placeholders.
- Do not copy the branding or design of existing trading apps; do not use real index names for simulated indices. The indices are Bullion 50 and Bullion 30.

## Testing expectations

- Domain logic: unit tests and property tests for money, WAC, P&L and ledger invariants.
- Every provider and persistence adapter must pass the shared contract suites in `application::test_support::contracts`. Passing them with the in-memory fakes proves nothing about PostgreSQL. Only dev-dependencies may enable the `test-support` feature.
- Repositories and constraints: integration tests against real Postgres (`sqlx::test`), in `tests/postgres*`, marked `#[ignore = "needs PostgreSQL"]`. `cargo test` must pass without a database; run `npm run db:test` too.
- Migrations: never edit a merged one. Each grants `bullion_app` the rights to its tables by name; extend the list in `only_the_listed_rights_exist` ([ADR-0009](docs/adr/0009-postgresql-startup-migrations-and-roles.md)). Never print a password or pass it as an argument.
- Concurrency (no overdraw) and idempotency tests are mandatory for trading changes.
- Authentication: rotation, reuse detection and revocation follow [ADR-0006](docs/adr/0006-authentication-and-sessions.md) and are tested.
- A refresh whose outcome is unknown is never repeated or resolved by the server, and no document or contract may tell a client to send the old token again (M5-2). Clients send one refresh at a time (M5-1). A device label never influences a decision (M5-8).
- Email codes and resets (M6): a wrong code is reported only after it was counted; the limit of one network is silent; an email starts only after a confirmed commit and is never repeated; `password/forgot` answers before any lookup. Never log or return a code. Emails go only through the `Background` port ([ADR-0010](docs/adr/0010-security-policy.md#emails-in-the-background)).
- A login stores its session only while the compared hash is current, and only a reset replaces a hash (M6-2, M6-3).
- A deletion is one call of `delete_user` and never repeated, by the server or a client ([ADR-0007](docs/adr/0007-portfolio-reset-and-account-deletion.md)). A migration that adds a table with data of users must replace this function and extend the test that searches every table.
- The functions of the clean-up have no parameters (M7-11). Their periods are in migration 0007 and in `policy.rs`; change both together, with a new migration, and only with approval.
- An audit entry that names a session is written only while the same transaction holds that session ([ADR-0008](docs/adr/0008-unit-of-work-and-account-lock.md#deleting-an-account)).
- The limits of emails and codes hold for a user, not for an address. Build no real email adapter before OQ-112 is decided.
- Registration is one transaction. Never repeat it automatically, in the server or the app (M4-10). Trust no proxy header (M4-3, OQ-106). The notice is a draft (`docs/PRIVACY_NOTICE_DRAFT.md`): never present it as approved, and change its version with its text (OQ-042).
- The server has separate connections for transactions, reads and the database check ([ADR-0009](docs/adr/0009-postgresql-startup-migrations-and-roles.md#connections)); do not merge them. Silent transaction connections must be solved before the database moves to another machine.
- Security numbers and rules follow [ADR-0010](docs/adr/0010-security-policy.md). They are only in `domain/src/security/policy.rs`; a change needs approval. Never make the feature `dev-email` a default or usable in a release build, never add password data without a confirmed right to redistribute it, and claim no NIST conformance (OQ-105).
- WebSocket changes: change the Rust message types and regenerate the JSON Schema and TypeScript types; never edit those by hand. Update the shared contract messages and their tests ([API_SPECIFICATION §7.7](docs/API_SPECIFICATION.md#77-contract-tests)).
- Simulator changes: deterministic golden tests and continuity tests.
- SQLx: keep the `.sqlx/` offline metadata current (`npm run db:prepare`); CI runs `--check`.
- Do not mark work done if tests fail; report failures honestly.

## Documentation maintenance

- The docs in `docs/` are the source of truth for intent. When the implementation changes a documented decision, update the document in the same change and add or amend an ADR in `docs/adr/` for architectural changes.
- Decision status lives in [docs/OPEN_QUESTIONS.md](docs/OPEN_QUESTIONS.md). Never turn a **Proposed** item into **Confirmed** yourself; only the owner confirms. Record new open questions there instead of assuming answers.
- Do not invent provider capabilities, licences or legal conclusions. Items marked ⚖ in [docs/COMPLIANCE_AND_DATA.md](docs/COMPLIANCE_AND_DATA.md) need professional review.
- Keep terminology and cross-references consistent across documents.

## Commands

From the repository root, unless noted. Setup is in [README.md](README.md#development).

| Task | Command |
|---|---|
| Install JavaScript dependencies | `npm ci` |
| Start / stop local PostgreSQL | `npm run db:up` / `npm run db:down` |
| Create the database roles / apply the migrations | `npm run db:roles` / `npm run db:migrate` |
| Tests that need PostgreSQL | `npm run db:test`, `npm run db:test:email` (with `dev-email`), `npm run db:roles:test` |
| Generate / check the query metadata | `npm run db:prepare` / `npm run db:prepare -- --check` |
| Run the mobile app | `npm run mobile` |
| Run the backend | `npm run backend` |
| Rust checks (in `backend/`) | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo clippy --workspace --locked -- -D warnings` (normal build, without `test-support`), `cargo test --workspace --locked`, `cargo build --workspace --locked` |
| Crate dependency rules | `npm run check:crates` |
| Transaction and repository ownership rules; no ports in `api` | `npm run check:ownership` |
| Add the local keys to `.env` (close editors first) | `npm run auth:keys` |
| Make the password blocklist | `npm run blocklist:generate` |
| Tests of the database, key and blocklist scripts | `npm run check:scripts` |
| Prove that release programs contain no development email | `npm run check:release` |
| Generate / check the API contracts | `npm run contracts:generate` / `npm run check:contracts` |
| JavaScript checks | `npm run format:check`, `npm run lint`, `npm run typecheck`, `npm run test` |
| Android bundle | `npm run build:check --workspace mobile` |

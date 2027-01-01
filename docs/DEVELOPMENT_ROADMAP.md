# Bullion — Development Roadmap

| | |
|---|---|
| **Status** | Phase 0 approved by the owner on 2026-12-23, Phase 1 on 2026-12-24 and Phase 2 on 2026-12-26. Phase 3 is in progress: the owner approved the sequence of its eight milestones and the plan of M1 on 2026-12-27. M1 to M6 are merged. The plan of M7 was approved on 2026-12-31; M7 is implemented; the final verification (step 7) and the owner's approval are outstanding. |
| **Last updated** | 2027-01-02 |
| **Related** | [REQUIREMENTS](REQUIREMENTS.md) · [ARCHITECTURE](ARCHITECTURE.md) · [OPEN_QUESTIONS](OPEN_QUESTIONS.md) · [CLAUDE.md](../CLAUDE.md) |

## Rules

1. Phases run in order. **A phase starts only after the project owner explicitly approves the previous phase's completion.** Phase 8 (mobile) may start early in parallel with Phase 7 if the owner approves, because by then the API and WebSocket contracts exist.
2. Each phase lists the items still open that must be settled before it starts ("Gate"), its deliverables, and its completion criteria. "Done" means every completion criterion is met, CI is green and the documentation is updated.
3. Scope inside a phase is limited to what is listed; anything else goes into `OPEN_QUESTIONS.md` or a later phase.
4. Every phase ends with a documentation pass: the docs must describe what was built, and any deviation must be recorded (ADR or document update).

5. **Deferred items are not blockers.** They are settled in the phase named in [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md), not earlier. Items already Confirmed there are not listed as gates.
6. **Proposed items in a gate** need the owner's confirmation, or a different choice, before the phase starts.

## Overview

```mermaid
flowchart LR
    P0[0 Docs and architecture] --> P1[1 Project foundations]
    P1 --> P2[2 Backend foundations]
    P2 --> P3[3 Database and auth]
    P3 --> P4[4 Instrument master]
    P4 --> P5[5 Market simulation]
    P5 --> P6[6 Market-data APIs and WebSockets]
    P6 --> P7[7 Paper trading and ledger]
    P6 -. optional parallel .-> P8[8 Mobile frontend]
    P7 --> P8
    P8 --> P9[9 Integration and testing]
    P9 --> P10[10 Deployment and presentation]
```

---

## Phase 0 — Documentation and architecture *(approved 2026-12-23)*
**Deliverables:** README, CLAUDE.md, the `docs/` set, ADRs 0001–0007.
**Completion criteria**
- [x] All documents exist and are consistent with one another (terminology, IDs, decision statuses).
- [x] The owner has reviewed OPEN_QUESTIONS and confirmed or changed the Proposed items needed for Phase 1; others may wait for their phase's gate.
- [x] No application code, project scaffolding, dependencies or migrations exist in the repository.
- [x] The owner explicitly approves Phase 0.

## Phase 1 — Project foundations *(approved 2026-12-24)*
**Gate:** owner approval of Phase 0. No open question blocks this phase.
**Deliverables**
- Monorepo skeleton per [ARCHITECTURE §16](ARCHITECTURE.md#16-repository-layout-confirmed-oq-060): npm Workspaces root, Cargo workspace with the six empty crates (`domain`, `application`, `simulator`, `infrastructure`, `api`, `server`), Expo app initialised with TypeScript and Expo Router, `contracts/`, `docker/`.
- Tooling: `rustfmt`, `clippy` (warnings denied), ESLint + Prettier, TypeScript `strict`, EditorConfig.
- MIT `LICENSE` file.
- `docker compose` for local PostgreSQL.
- First GitHub Actions workflow: Rust format/lint/test; mobile lint/typecheck/test; dependency audit; secret scanning; build verification. Later phases add checks as their code appears.
- `.env.example`, `.gitignore`, contribution conventions (branching, commits).

**Completion criteria**
- [x] A clean clone builds both apps with documented commands. (Checked on Windows; for the mobile app this is the Android JavaScript bundle, not an APK.)
- [x] CI runs on pull requests and passes.
- [x] Crate dependency direction is enforced (only the edges allowed in ARCHITECTURE §16; checked by a CI script).
- [x] README development instructions updated.

## Phase 2 — Backend foundations *(approved 2026-12-26)*
**Gate:** OQ-061, OQ-063 and OQ-064, all Confirmed on 2026-12-24. The owner approved the Phase 2 plan on 2026-12-24.
**Deliverables**
- Configuration loading and validation; composition root with provider selection by environment variables (each adapter can be a stub that reports itself unavailable); the central data-mode policy; feature availability.
- Port traits for all five provider ports and the supporting ports (Clock, IdGenerator, QuoteSource, the units of work, AccountPersistence, and the order, trade, ledger, holding and portfolio repositories). Traits and in-memory fakes only; no SQLx ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)).
- Domain value objects: `Money` and `Price` in whole paise with checked arithmetic and explicit rounding, `Quantity`, IDs; the order state machine.
- Axum server: routing, request IDs, structured logging/tracing, problem-details error mapping, `/health`, `/ready`.
- OpenAPI generation (utoipa) → `contracts/openapi.json`, with a CI drift check; TS type generation pipeline.
- In-memory fake adapters for tests, and complete contract-test suites for the ports as they are now. Later adapters run the same suites; suites grow with their ports.

**Milestones.** One at a time; each is tested and reviewed by the owner before the next starts.

| # | Milestone |
|---|---|
| M1 | Domain values: `Money`, `Price`, `Quantity`, typed IDs, rounding |
| M2 | Order state machine |
| M3 | Ports and the domain types they need. The ownership design is in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md) (OQ-095). |
| M4 | In-memory fakes and contract-test suites. What they prove, and what still needs PostgreSQL, is in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md#what-the-tests-prove). |
| M5 | Configuration, data-mode policy, stub adapters, composition root. No provider supplies data yet, and `MARKET_DATA_MODE=real` always fails startup. |
| M6 | HTTP server: `/health`, `/ready`, request IDs, structured logs, problem details, limits for slow clients, clean stop (OQ-096) |
| M7 | Contract generation and CI drift check: `contracts/openapi.json` and its TypeScript types (OQ-097) |
| M8 | Documentation pass and clean-clone check |

**Completion criteria**
- [x] An unknown provider value fails startup with a clear error (tested).
- [x] Every row of the table in ARCHITECTURE §7.5 is covered by a unit test of the data-mode policy, including both providers set to `none`.
- [x] Stub adapters report themselves unavailable and return `Unsupported`; `/ready` reports server readiness and feature availability separately (tested).
- [x] Domain crate unit tests cover the money arithmetic and state-machine transitions.
- [x] The OpenAPI document is generated and the CI drift check fails on an intentional mismatch.

## Phase 3 — Database and authentication
**Status:** in progress. The sequence of its milestones and the plan of M1 were approved on 2026-12-27. M1 to M6 are merged. The plan of M7 was approved on 2026-12-31; M7 is implemented; the final verification (step 7) and the owner's approval are outstanding. M8 is not authorised.
**Gate:** OQ-019, OQ-044, OQ-065 and OQ-098, all Confirmed on 2026-12-27, together with the technical decisions P3-D1 to P3-D11 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#g-technical-decisions-for-phase-3)). The milestone sequence below is approved.
**Deliverables**
- SQLx migrations for identity (users, sessions, refresh tokens, email codes), accounts, portfolios, ledger, audit, data mode and `watchlists` tables (others arrive with their phases).
- SQLx offline metadata (`.sqlx/`) and the CI strategy from ARCHITECTURE §17.
- PostgreSQL startup check, separate migration command and separate database roles ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md)).
- First part of the `virtual` AccountProvider with its PostgreSQL adapter: opening an account, reading it and locking it ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)). Order checks, holdings and portfolio reset follow in Phase 7. No table of Phase 7 is created (OQ-098).
- Register (creating the virtual account, its first portfolio with a ₹10,00,000 ledger credit, the watchlist `Watchlist` and the first session, with the 18+ declaration and the accepted notice version), email verification with a six-digit code, login, sliding 30-day sessions with refresh rotation and reuse detection, logout, session list and per-device revocation, password reset, `/me`, account deletion.
- Ed25519 token signing with the private key held only by the backend.
- `EmailSender` port with a development adapter that sends nothing and writes codes to a local file that Git ignores (P3-D9). The real email service is deferred to Phase 10 (OQ-085).
- Rate limiting on auth endpoints; audit events.

**Not in this phase:** watchlist and account endpoints, orders, holdings and portfolio reset (Phase 7); mobile screens and token storage on the device (Phase 8); a real email service and any public release (Phase 10).

### Milestones of Phase 3
**Sequence approved** by the owner on 2026-12-27: the eight milestones and their order. This approves no individual milestone. Each one, starting with M1, is planned, submitted to the owner and explicitly approved before its implementation, one at a time, following the workflow in [CLAUDE.md](../CLAUDE.md#current-phase). The decisions they cite are Confirmed. The modules, tests and criteria listed here are proposals that the plan of each milestone refines.

Every milestone also needs all existing checks to pass, documents and contracts that match the code, and, if it adds a library, that library's review and approval (P3-D8).

| # | Milestone | Depends on | Must be decided first |
|---|---|---|---|
| M1 | Database foundation | Start of Phase 3 | SQLx and its tools (P3-D8); open details of ADR-0009 |
| M2 | Accounts on PostgreSQL | M1 | Errors of operations without a table |
| M3 | Security building blocks | M1 | **OQ-100 (security numbers) and OQ-101**; security libraries (P3-D8) |
| M4 | Registration and `/me` | M2, M3 | Traits of the wider registration transaction; draft notice; request fields |
| M5 | Login and sessions | M4 | – |
| M6 | Email codes and password reset | M5 | – (limits come from OQ-100) |
| M7 | Account deletion and clean-up | M6 | **OQ-102** (amends ADR-0008) |
| M8 | Closeout | M7 | – |

**Why this order.** M1 and M2 come first because they test the riskiest assumption: that the transaction and lock design of Phase 2 holds on PostgreSQL. M3 can then be reviewed without HTTP or users. Registration, sessions and codes each need the one before. Deletion comes last, because it must cover every table that the phase adds.

#### M1 — Database foundation
- **Status:** plan approved on 2026-12-27 with the details M1-1 to M1-10 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m1)). Merged on 2026-12-28.
- **Objective:** a server that starts only with a reachable, current PostgreSQL database.
- **Scope:** SQLx and the connection pool; the database setting, treated as a secret; the first migration with `market_data_mode`; the migration command; both roles; schema and mode checks at startup (P3-D1, P3-D2, P3-D6, P3-D7); a database check in `/ready`; `.sqlx/` and PostgreSQL tests in CI.
- **Modules:** `backend/migrations`, `infrastructure`, `server` (config, startup, composition), `application` (readiness), `api` (health), `contracts`, `docker`, CI, README.
- **Tests:** unit tests still run without PostgreSQL; migrating an empty database; start refused when the database is missing, outdated or of another mode; database lost and restored while running; rights of the application role; the password appears in no output.
- **Done when:** a clean clone can migrate and start by following the README; `/ready` gives `503` while the database is away and `200` once it is back; `cargo sqlx prepare --check` runs in CI; the application role is refused a schema change.

#### M2 — Accounts on PostgreSQL
- **Status:** plan approved on 2026-12-28 with the details M2-1 to M2-10 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m2)). Merged on 2026-12-28.
- **Objective:** prove the promises of ADR-0008 on a real database.
- **Scope:** `users` (only what the foreign key needs), `accounts`, `portfolios` and `cash_ledger_entries`; the PostgreSQL units of work and `AccountPersistence`; opening, locking and reading balances in the `virtual` adapter; partial availability (P3-D3). No table of Phase 7.
- **Modules:** `infrastructure` (persistence, `virtual` adapter), migrations, contract-test wiring, `server` (composition).
- **Tests:** the 26 persistence and 5 provider cases listed in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md#contract-tests-in-phase-3-and-phase-7); each refused operation; a connection dropped with an open transaction; the ledger invariant; no `UPDATE` or `DELETE` on the ledger by the application role.
- **Done when:** all 31 cases pass on PostgreSQL in CI; the postponed cases are in one list by name; `portfolio_reset` is `false`; `/ready` still reports `TRADING` as unavailable.

#### M3 — Security building blocks
- **Objective:** reviewed cryptography and limits before any endpoint uses them.
- **Status:** plan approved on 2026-12-28 with the decisions M3-1 to M3-11 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m3)), which settle OQ-100 and OQ-101. Merged on 2026-12-29. The rules are in [ADR-0010](adr/0010-security-policy.md).
- **Scope:** ports and adapters for password hashing, access tokens with `kid`, secure random values, keyed hashes of codes, and `EmailSender` with the development adapter; the rate limiter; domain types for email, password and sessions; the key settings. No endpoint.
- **Modules:** `domain`, `application` (ports, rate limiter), `infrastructure` (security), `server` (config, composition), `.env.example`, `.gitignore`.
- **Tests:** expired and altered tokens, another algorithm and an unknown `kid` are refused; codes keep leading zeros; limits at their exact edges with a fixed clock; secrets appear in no debug output or log; the development adapter cannot be activated in a production build.
- **Done when:** every approved number is in one place and tested; hashing does not block the async threads; the release build contains no way to write codes to a file.

#### M4 — Registration and `/me`
- **Status:** plan approved on 2026-12-29 in its third revision, with the decisions M4-0 to M4-10 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m4)). Merged.
- **Objective:** the first complete use case, from HTTP to PostgreSQL.
- **Scope:** `POST /auth/register` and `GET /me`; one transaction for identity, account, portfolio, credit, watchlist (the user's default) and session (P3-D4); the 18+ declaration and notice version (OQ-044, P3-D10); tables for sessions, refresh tokens, `watchlists` and `audit_log`; token check for requests; field errors; limits on registration.
- **Settled in the plan:**
  - Transactions, reads and the database check have separate connections ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#connections)). This was a condition of the M2 approval. A limit for each account stays a condition for Phase 7.
  - No proxy is trusted ([ADR-0010](adr/0010-security-policy.md#the-address-of-the-client)). This was a condition of the M3 approval. Hosting behind a proxy needs OQ-106.
- **Limitation:** no verification email is sent until M6, where users registered earlier can request a code.
- **Modules:** `application` (`RegistrationService`, `ProfileService`, `AuthenticationService`, registration transaction), `infrastructure`, `api`, `contracts`, `check:ownership`, ADR-0008.
- **Tests:** a failure at each step stores nothing; parallel registrations with one email, also in other letter case, create one user; a missing declaration is refused; the ledger invariant; a token of an unknown user is refused safely.
- **Done when:** a registration stores all records or none; cash equals the ledger sum of ₹10,00,000; the notice version and time are stored; the ownership check covers the new access.

#### M5 — Login and sessions
- **Status:** plan approved on 2026-12-30 in its third revision, with the decisions M5-1 to M5-14 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m5)). Merged.
- **Objective:** several devices with independent sessions.
- **Scope:** login, refresh with rotation and reuse detection, logout, session list, revocation of one device, limits on failed logins. The login performs the delay that the rate limiter asks for and limits how many logins wait at once.
- **Settled in the plan:**
  - Strict reuse detection, and what a client must do after a refresh with an unknown outcome ([ADR-0006](adr/0006-authentication-and-sessions.md#rules-for-clients)).
  - The session list is read page by page ([API_SPECIFICATION §3.4](API_SPECIFICATION.md#34-pagination)).
- **Limitations at that time, since resolved:** no way back without a password (until M6), and nothing removed old sessions and tokens (until M7).
- **Modules:** migration 0005, `domain`, `application` (`LoginService`, `SessionService`), `infrastructure`, `api`, `contracts`, `check:ownership`, ADR-0006, ADR-0008, ADR-0009, ADR-0010.
- **Tests:** a reused token; two refreshes at once; a session that moves forward and one unused for 30 days; two devices; the session of another user is `404`; unknown email and wrong password give the same answer.
- **Done when:** reuse revokes the session, and the revocation is stored although the request fails; ending one session leaves the others working.

#### M6 — Email codes and password reset
- **Status:** plan approved on 2026-12-30 in its eighth revision, with the decisions M6-1 to M6-15 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m6)). Merged.
- **Objective:** verified addresses, and a way back into an account.
- **Scope:** `email_codes`; verify, resend, forgot and reset; sending only after the commit.
- **Settled in the plan:**
  - Someone who knows an email address can use up its attempts and block the password reset of that user. One network can no longer do this for a whole day; what remains is OQ-109. Attempts and sent emails are stored and changed atomically ([ADR-0010](adr/0010-security-policy.md#blocking-the-reset-of-another-user)). This was a condition of the M3 approval.
  - A login with an old password leaves no session behind after a simultaneous password reset (M6-2). This was a condition of the M5 approval.
  - Password hashes are not renewed at a login (M6-3).
- **Limitation:** only a development build can send codes, into a local file, until an email service is chosen (OQ-085). Nothing removed old codes and attempts until M7.
- **Modules:** migration 0006, `domain`, `application` (`EmailVerificationService`, `PasswordResetService`, port `Background`), `infrastructure`, `api`, `server`, `contracts`, `check:ownership`, CI, ADR-0006, ADR-0008, ADR-0009, ADR-0010.
- **Tests:** expiry, cooldown, sending limits and attempts at the approved values, also under parallel guesses; a code works once and only for its purpose; `forgot` answers the same for unknown addresses; no code in a log or response.
- **Done when:** parallel guesses cannot pass the attempt limit; a reset ends every session; a code is never sent for a transaction that was rolled back.

#### M7 — Account deletion and clean-up
- **Status:** plan approved on 2026-12-31 in its third revision, with the decisions M7-1 to M7-14 and the details M7-D1 to M7-D8 ([OPEN_QUESTIONS, section G](OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m7)). Implemented; the final verification (step 7) and the owner's approval are outstanding.
- **Objective:** a deleted user leaves nothing behind that identifies them.
- **Gate:** OQ-102, with the amendment of ADR-0008. Confirmed.
- **Scope:** `DELETE /me` with the password (P3-D5); removal of the identity from `audit_log`; the periodic removal of expired sessions, tokens and codes.
- **Settled in the plan:**
  - A deletion locks the account, then the user, then every session by ID ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#deleting-an-account)).
  - Entries of `audit_log` stay without user, session and request ID. A session of an entry must belong to its user ([DATABASE_DESIGN §4.7](DATABASE_DESIGN.md#47-audit)).
  - PostgreSQL's clock decides which records are old ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#functions)).
- **Limitations:** a deletion cannot be undone, and no backups exist. Who cannot sign in cannot delete their account (OQ-111). After a deletion, the limits of emails to an address start again (OQ-112).
- **Modules:** migration 0007, `domain`, `application` (`UserDeletionService`, `CleanUpService`), `infrastructure`, `api`, `server`, `contracts`, `check:ownership`, ADR-0006 to ADR-0010.
- **Tests:** a search of every table for the user; deletion while another transaction holds the account; a wrong password deletes nothing; other users are untouched; the application role still cannot delete single ledger entries.
- **Done when:** no row belongs to the deleted user, and the test fails if a new table with user data is not covered.

#### M8 — Closeout
- **Objective:** the evidence for the owner's decision on Phase 3.
- **Scope:** documentation corrections only.
- **Modules:** `docs`, README, CLAUDE.md.
- **Tests:** the full suite; a clean clone that follows the README; a review of the logs for secrets and personal data.
- **Done when:** every criterion below has evidence, and postponed or open items are listed.

**Completion criteria**
- [ ] Integration tests against real Postgres for every auth flow, including refresh-token reuse, the session moving forward on refresh and expiring after 30 unused days, code expiry, cooldown and attempt limits (also under parallel guesses), two devices with separate sessions, and password reset signing out every device.
- [ ] Account deletion leaves no row belonging to the user (tested). Each later phase that adds user data extends this test.
- [ ] The ledger invariant (cash balance = sum of entries) holds after registration (tested).
- [ ] `cargo sqlx prepare --check` passes in CI.
- [ ] No secrets or personal data in logs (verified by test or review checklist).
- [ ] The account contract tests of Phase 3 pass on PostgreSQL, and those that wait for Phase 7 are listed by name (OQ-098).
- [ ] The server refuses to start without a reachable, current database, and `/ready` answers `503` if it is lost later (P3-D1, P3-D2; tested).
- [ ] Production cannot activate the development email adapter (P3-D9; tested).

**Not a criterion of this phase, but outstanding:** legal review of the 18+ declaration, the privacy notice and the retention obligations. It is mandatory before any public release (OQ-042, Phase 10).

## Phase 4 — Instrument master
**Gate:** OQ-003, OQ-004, OQ-006, OQ-074.
**Decided during this phase:** OQ-082 (the exact 50 companies). The terms of the official NSE and BSE files (OQ-030) are reviewed before anything is imported.
**Deliverables**
- Tables: exchanges, companies, securities, instruments, provider mappings, index constituents.
- `local` InstrumentProvider adapter + reference data for 50 companies with NSE/BSE listings, verified against the official files, with source and date recorded.
- Instrument sync job (idempotent; preserves UUIDs; sets primary listings).
- APIs: instrument search, instrument detail, security detail, company detail.
- The `local` adapter passes the InstrumentProvider contract tests, which exist since Phase 2 and are extended where needed.

**Completion criteria**
- [ ] 50 companies loaded; each listing has a unique UUID and a mapping for every configured provider.
- [ ] Listings with the same ISIN share one security; every security with an active listing has exactly one primary, including BSE-only securities (tested).
- [ ] Re-running the sync makes no changes and preserves UUIDs (tested).
- [ ] Search meets NFR-PERF-04.

## Phase 5 — Market simulation
**Gate:** OQ-020, OQ-023, OQ-024, OQ-026 to OQ-028, OQ-069 to OQ-071, OQ-073.
**Decided during this phase:** OQ-090 (constituents and calculation of Bullion 50 and Bullion 30).
**Deliverables**
- Simulator crate (pure, deterministic): fair-value, listing, spread, depth, volume and index models.
- `MarketClock` with exchange hours, a separate holiday calendar per exchange, and demo mode (off by default).
- Official NSE and BSE holiday lists for the years covered, checked and recorded; terms of use reviewed.
- History generator → `candles`; `synthetic` HistoricalDataProvider adapter.
- Live engine; `simulated` LiveMarketDataProvider adapter; checkpointing and fast-forward.
- Contract tests for both adapters; golden, property and continuity tests (MARKET_SIMULATION §11).

**Completion criteria**
- [ ] Same seed → identical output (golden tests).
- [ ] Every invariant in MARKET_SIMULATION §8.4 is tested and passing.
- [ ] A run stopped and recovered from a checkpoint produces the same candles as an uninterrupted run (tested).
- [ ] On a holiday, prices, depth and indices do not change; an unverified calendar year keeps the market closed (tested).
- [ ] Demo mode produces continuous 24-hour candles, and a mode mismatch stops startup (tested).
- [ ] All outputs carry simulated provenance.

## Phase 6 — Market-data APIs and WebSockets
**Gate:** OQ-068.
**Deliverables**
- MarketDataHub (sequence numbers, provenance, freshness, latest-state cache, candle aggregator, broadcast).
- REST: market status, overview, quotes, depth, candles, capabilities, disclosures.
- WebSocket gateway: auth, subscribe/unsubscribe, snapshot/update, heartbeats, conflation, slow-consumer eviction, limits, close codes.
- JSON Schema generated from the Rust message types, generated TS types, CI drift check, shared example messages and the backend contract tests ([API_SPECIFICATION §7.7](API_SPECIFICATION.md#77-contract-tests)).

**Completion criteria**
- [ ] The backend half of the contract tests covers every area in API_SPECIFICATION §7.7 that applies to it.
- [ ] Startup refuses a mix of real and simulated providers, or a database of the other kind, and records with the wrong provenance are dropped (tested).
- [ ] Replacing only the historical or only the live adapter with a test adapter of the same kind works without other changes (tested).
- [ ] WebSocket tests cover snapshot-after-subscribe, reconnect/resync, lag recovery and eviction of slow consumers.
- [ ] A load test meets NFR-PERF-02 and NFR-SCALE-01 on the reference machine.
- [ ] Chart history plus the live candle is continuous across the boundary (tested end to end).

## Phase 7 — Paper trading and ledger
**Gate:** OQ-014, OQ-017, OQ-022 and OQ-104 (whether PostgreSQL enforces that the cash equals the ledger). The plan must also add a limit for each account, so that one busy account cannot hold every connection for transactions ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#consequences)). (OQ-099 and OQ-103, on watchlist entries and the default watchlist, were Confirmed on 2026-12-27.)
**To settle in the plan:** how requests that wait for one locked account are kept from using up all connections of the server ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#consequences)). Condition of the approval of M2 of Phase 3.
**Done during this phase:** OQ-077. Development starts with illustrative rates; exact rates are then verified against official sources and added as a new schedule version. Until that is done, every schedule stays marked illustrative.
**Deliverables**
- Tables: orders, order events, trades, trade charges, charge schedules and rules, holdings, watchlist items (a listing with its security, OQ-099); the foreign key from ledger entries to trades. The same migration replaces `delete_user`, so that a deletion covers the new tables, and the time of a deletion with many records is measured again ([ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md#the-deletion-as-built-in-m7)).
- `paper` ExecutionProvider (priced from the quote `OrderService` passes to it), and the rest of the `virtual` AccountProvider: order checks, holdings and portfolio reset.
- OrderService and SettlementService with the transaction pattern from ARCHITECTURE §11; idempotency; verified-email check; charge schedule; WAC and P&L.
- Portfolio reset and the read-only Portfolio History endpoints.
- APIs: order preview, place, get and list; trades; account; ledger; holdings; portfolio summary; watchlists; `account_event` notifications.

**Completion criteria**
- [ ] Concurrency test: N parallel buys exceeding the balance → no overdraw; the total debited ≤ the balance.
- [ ] Idempotency tests: replay returns the same order; a different body with the same key → `IDEMPOTENCY_KEY_REUSED`; N simultaneous duplicates → one order and N identical responses; rollback of the first attempt lets a duplicate proceed.
- [ ] Property tests: ledger sum = balance; replaying trades reproduces holdings; net total P&L = cash + current value − initial capital.
- [ ] The worked example in API_SPECIFICATION §5.8.3 passes to the paisa, including day P&L.
- [ ] Buying on one exchange and selling on the other uses one holding; two ISINs of one company stay separate (tested).
- [ ] Changing the charge schedule leaves existing trades unchanged (tested).
- [ ] Reset gives a ₹10,00,000 portfolio with no holdings, visible orders or P&L, keeps watchlists, and is harmless when repeated; an order retried after a reset returns the original (tested).
- [ ] Archived portfolios are readable, absent from the normal lists, unchanged by later price moves, and cannot be modified (tested).
- [ ] An unverified user cannot place an order (tested).
- [ ] Two devices signed in to one account see the same state after an order from either (tested).
- [ ] Watchlist rules hold, also under parallel requests: exactly one default per user, chosen by the user or promoted by display order after a deletion; the last list cannot be deleted; a security appears once per list, whichever exchange was selected (tested).
- [ ] All order rejection codes covered by tests.
- [ ] Every contract test postponed in Phase 3 runs on PostgreSQL, and the list of postponed cases is empty ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#contract-tests-in-phase-3-and-phase-7)).

## Phase 8 — Mobile frontend
**Gate:** OQ-034, OQ-052.
**Decided during this phase:** OQ-050 (chart library), OQ-051 (state management), OQ-053 (Expo Go or development builds).
**Deliverables**
- Expo Router navigation: auth flow with email verification and password reset; session list; portfolio reset and account deletion with clear confirmations; a read-only Portfolio History section; tabs Markets, Watchlist, Portfolio, Orders; instrument detail with chart, depth and order ticket; account and ledger; About/disclosures; licences screen.
- Typed API client from the generated contract; WebSocket manager with reference-counted subscriptions, backoff, resync and app-state (background/foreground) handling; the app half of the WebSocket contract tests.
- Secure token storage; formatting (₹, Indian digit grouping, IST); exchange choice on the order ticket.
- A persistent "Simulated data" indicator and demo-mode banner; a first-run disclosure.
- Original Bullion visual design.

**Completion criteria**
- [ ] Every MVP user journey works against a local backend on an Android emulator and a physical device.
- [ ] No floating-point arithmetic is used for money (amounts stay as decimal strings, formatted with a decimal-safe approach).
- [ ] Simulated-data indicators are visible on every price-bearing screen (review checklist).
- [ ] WebSocket contract tests pass in the app, and the manual checks in API_SPECIFICATION §7.7 are done on a real device.
- [ ] Component tests for formatting and key screens.

## Phase 9 — Integration and testing
**Gate:** OQ-025.
**Deliverables:** end-to-end tests on an Android emulator (register → verify email → buy → sell → P&L, reset, delete account); load and soak test of WebSockets; security review against the ASVS L1 checklist; data export (DPDP access right); documentation reconciliation.
**Completion criteria**
- [ ] E2E suite green in CI (or in a documented manual run, if emulator CI is impractical).
- [ ] NFR targets measured and recorded.
- [ ] Every document matches the implementation; deviations recorded in ADRs.

## Phase 10 — Deployment and portfolio presentation
**Gate:** OQ-106 (trusted proxies), OQ-107 (registration reveals known addresses), OQ-105 (two gaps of the security policy), OQ-108 (unverified accounts), OQ-109 (blocking a password reset), OQ-110 (email after a changed password), OQ-111 (deletion without being able to sign in), OQ-112 (emails to one address, before any real email service), a solution for [silent database lines](adr/0009-postgresql-startup-migrations-and-roles.md#connections) if the database is on another machine, clocks of the server and of PostgreSQL that are [set automatically](adr/0009-postgresql-startup-migrations-and-roles.md#functions), OQ-083 (hosting provider), OQ-084 (Android signing and distribution), OQ-085 (email service), OQ-042 (legal review), and a repeat of the regulatory source check ([COMPLIANCE_AND_DATA.md §11](COMPLIANCE_AND_DATA.md#11-source-verification-record)).
**Order matters:** the backend and PostgreSQL must be running in the cloud, with a working email service, before the APK is given to anyone else. Email verification is required for trading, so without a real email service nobody else could use the app.

**Deliverables:** production Docker image; deployment pipeline; PostgreSQL with backups; TLS; secrets in the platform store; a hosted deployment using the exchange calendar; a signed APK with checksum, for example on GitHub Releases; installation and update instructions ([ARCHITECTURE §18.1](ARCHITECTURE.md#181-installing-and-updating-the-apk)); README with architecture diagram, screenshots (simulated labels visible) and a demo video; a market-data provider-swap demonstration (for example a second stub adapter selected through configuration).
**Completion criteria**
- [ ] A reviewer can install the APK by following the instructions, and use it against the hosted backend.
- [ ] Updating an installed app to a newer APK keeps the user signed in and works as documented.
- [ ] Backups and restore have been tested once.
- [ ] Disclosures, privacy notice and attributions are present.
- [ ] The mandatory legal review (OQ-042) has taken place, including the 18+ self-declaration, the privacy notice and retention, and the notice is final. Its findings are addressed or explicitly accepted as risks by the owner.

## Not scheduled

These are not part of any phase above and need a separate decision: licensed live or historical data (OQ-031, OQ-032), news (OQ-033), Redis (OQ-066), TimescaleDB (OQ-067), several portfolios per user, and a Google Play release.

# Bullion — Architecture

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23 |
| **Last updated** | 2027-01-02 |
| **Related** | [ADR-0001](adr/0001-hexagonal-architecture.md) · [ADR-0002](adr/0002-provider-abstraction.md) · [ADR-0003](adr/0003-postgresql-database.md) · [ADR-0004](adr/0004-modular-monolith.md) · [ADR-0005](adr/0005-integer-paise.md) · [ADR-0006](adr/0006-authentication-and-sessions.md) · [ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md) · [ADR-0008](adr/0008-unit-of-work-and-account-lock.md) · [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md) · [DATABASE_DESIGN](DATABASE_DESIGN.md) · [API_SPECIFICATION](API_SPECIFICATION.md) · [MARKET_SIMULATION](MARKET_SIMULATION.md) |

**Confirmed** in this document: hexagonal architecture, modular monolith, monorepo (npm Workspaces and Cargo), the repository and crate layout (§16), the five provider ports and their replacement rules, the canonical-model and identifier rules in §6, strict separation of real and simulated data, the frontend-only-talks-to-backend rule, backend-only credentials, the confirmed stack, security/ISIN holdings, integer-paise storage, trading-charge requirements, the authentication and session rules in §9, portfolio reset, account deletion, multi-device use, the WebSocket contract tests, Docker, GitHub Actions and the distribution approach in §18. **Proposed**: the detailed mechanisms that implement these requirements, and numeric parameters not stated as confirmed. [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md) holds the status of each.

---

## 1. Goals and architectural drivers

1. **Market-data provider independence** (primary driver). Instrument, historical and live-data sources must each be replaceable with only a new adapter, configuration, mappings and tests ([ADR-0002](adr/0002-provider-abstraction.md)). Paper execution and virtual accounts are Bullion's own components and must not depend on which data provider is chosen. The exact guarantees are in §7.4.
2. **Financial correctness.** Integer-paise amounts, explicit rounding, an append-only ledger, atomic order settlement, no overdraw.
3. **Streaming performance.** Fan-out of ~100 listings × ~1 update/s to hundreds of clients, without slow clients degrading others.
4. **Testability and reproducibility.** Deterministic simulation and in-memory adapters for tests.
5. **Proportionate complexity.** One deployable process, one database; optional infrastructure only when a measured need exists.

## 2. Glossary

| Term | Meaning |
|---|---|
| **Company** | The underlying business (an issuer). Not directly tradable. |
| **Security** | One share class of a company, identified by its ISIN. The unit of ownership: holdings are per security. |
| **Exchange** | `NSE` or `BSE`. |
| **Listing** | A security listed on one exchange. The unit of trading. |
| **Instrument** | Bullion's internal record, with its own UUID, for one quotable entity: a listing (`EQUITY`, tradable) or an index (`INDEX`, display only). Every listing is exactly one instrument. |
| **Primary listing** | The one listing of a security used for valuation and index calculation (§6.6). |
| **Provider** | An external or internal source of data or execution (for example, the Bullion simulator, or a hypothetical licensed vendor). |
| **Port** | A Rust trait owned by the application layer describing what the application needs. |
| **Adapter** | A concrete implementation of a port. |
| **Provenance** | Metadata describing where a datum came from, whether it is simulated, its timestamp and freshness (§6.4). |
| **Quote** | A point-in-time snapshot of an instrument's market state: LTP, best bid/ask, session OHLC, volume. |
| **Depth** | Price levels and quantities on each side of the (simulated) order book. |
| **Candle** | OHLCV aggregate for an interval bucket. |
| **Tick** | One simulated market update for a listing. Ticks are not persisted initially. |
| **Order** | A user's instruction to buy or sell. |
| **Trade** | A fill of a user's order (a paper execution). Not to be confused with market ticks. |
| **Virtual account** | A user's paper-money account. It holds portfolios. Distinct from the **user** (identity). |
| **Portfolio** | One run of paper trading within an account: starting capital, cash, ledger, orders, trades, holdings and P&L. Exactly one is active; a reset archives it. |
| **Portfolio History** | The read-only section of the app that shows archived portfolios. |
| **Portfolio reset** | Archives the active portfolio and opens a new one with ₹10,00,000. The user, watchlists and preferences are untouched. |
| **Account deletion** | Permanently deletes the user and everything belonging to them. |
| **Auth session** | One login on one device. It expires after 30 days without a refresh; each successful refresh restarts the 30 days. A user may have several. Not to be confused with a market **session**. |
| **Market-data mode** | `SIMULATED` or `REAL`: the kind of market data a deployment serves. Enforced centrally by the data-mode policy (§7.5). |
| **Ledger entry** | An immutable cash movement in a portfolio. |
| **Cost basis** | The purchase value, excluding charges, of the shares still held. |
| **Charge schedule** | An immutable, versioned set of rules for the seven simulated trading charges (§11.6). |
| **Session** | A market-hours phase (`PRE_OPEN`, `OPEN`, `CLOSED`) for an exchange. |
| **Demo mode** | A configuration in which the market clock treats the market as open at all times (§10, [MARKET_SIMULATION.md §9](MARKET_SIMULATION.md#9-market-hours-and-demo-mode)). |

## 3. System context

```mermaid
flowchart LR
    user([Android user]) --> app[Bullion mobile app<br/>React Native · Expo]
    app -- HTTPS REST /api/v1 --> be[Bullion backend<br/>Rust · Axum · Tokio]
    app -- WSS /api/v1/ws --> be
    be --> db[(PostgreSQL)]
    be -. future, optional .-> vendors[Licensed market-data providers]
    be -. optional, when justified .-> redis[(Redis)]
    classDef future stroke-dasharray: 5 5
    class vendors,redis future
```

**Responsibilities**

| Component | Owns | Must not |
|---|---|---|
| Mobile app | Presentation, navigation, local UI state, secure token storage, client-side formatting (IST, ₹, Indian digit grouping), rendering provenance labels. | Call vendors directly; hold provider credentials; compute authoritative balances or P&L; use floating point for displayed money beyond formatting. |
| Backend | Authentication, instrument master, market-data normalisation and fan-out, the simulator, the order lifecycle, paper execution, the ledger, portfolio calculations, provenance, and the only authoritative copy of each user's account, shared by all their devices. | Leak vendor payloads, identifiers or error messages to clients. |
| PostgreSQL | Durable state: users, reference data, provider mappings, orders, trades, ledger, holdings, candles, simulator checkpoints, audit. | Hold transient tick streams (initially). |

## 4. Hexagonal architecture

### 4.1 Layers

```mermaid
flowchart TB
    server["Composition root<br/>server crate"]
    subgraph Interface["Interface layer (driving adapters)<br/>api crate"]
        http[HTTP handlers · Axum]
        ws[WebSocket gateway]
        jobs[Startup and background jobs]
    end
    subgraph Application["Application layer<br/>application crate"]
        svc[Use-case services<br/>AuthService · InstrumentService · MarketDataService<br/>OrderService · SettlementService · PortfolioService · WatchlistService]
        ports{{Ports: provider ports, repository ports,<br/>Clock, IdGenerator, PasswordHasher, AccessTokens, EmailSender}}
    end
    subgraph Domain["Domain layer (pure)<br/>domain crate"]
        model[Entities and value objects<br/>Money · Price · Quantity · Order state machine<br/>WAC and P&L rules · Charges calculation]
    end
    subgraph Infrastructure["Infrastructure layer (driven adapters)<br/>infrastructure crate"]
        pg[Postgres repositories · SQLx]
        sim[Simulator adapters]
        paper[Paper execution adapter]
        virt[Virtual account adapter]
        local[Local instrument adapter]
        sec[Argon2 hasher · access tokens · codes]
    end
    simcrate["Simulation engine (pure)<br/>simulator crate"]
    server --> Interface
    server --> Infrastructure
    Interface --> Application
    Interface --> Domain
    Application --> Domain
    Infrastructure -. implements .-> ports
    Infrastructure --> Domain
    Infrastructure --> simcrate
    simcrate --> Domain
```

This is the planned system. Of the services, `ReadinessService`, `RequestIdService`, `AuthenticationService` (checks tokens and limits), `RegistrationService`, `LoginService`, `SessionService`, `EmailVerificationService`, `PasswordResetService` and `ProfileService` exist so far. The last seven are parts of the drawn `AuthService`: each use case has its own service. `MarketClock` does not exist yet. Four of the five provider adapters are stubs. The fifth, `virtual`, can open, lock and read accounts in PostgreSQL since M2 of Phase 3. Registration opens accounts with it since M4. The [roadmap](DEVELOPMENT_ROADMAP.md) says when each part follows.

Arrows show compile-time dependencies. The `server` crate may depend on all the others; only its two main edges are drawn. The full list is in §16.

| Layer | Contains | May depend on | Must not depend on |
|---|---|---|---|
| **Domain** | Value objects (`Money`, `Price`, `Quantity`, `InstrumentId`), entities (`Order`, `Trade`, `Holding`, `LedgerEntry`), invariants, the order state machine, WAC and P&L arithmetic, charge calculation from a supplied schedule. | `rust_decimal`, `uuid`, `time`/`chrono`, `serde` (derive only), `thiserror`. | Tokio, Axum, SQLx, any adapter, wall-clock time, randomness. |
| **Application** | Use-case services, port traits, DTOs between layers, transaction orchestration through a unit-of-work port. | Domain; `async-trait` or native async traits. | Concrete adapters, SQLx types, Axum types. |
| **Infrastructure** | Adapters implementing ports (Postgres, simulator, paper execution, virtual account, local instruments, security primitives). | Application (for port traits), domain, the simulator crate, external crates. | Interface layer. |
| **Interface** | Axum routers, extractors, request/response mapping, WebSocket gateway, OpenAPI annotations, background-job runners. | Application, domain types for mapping. | Infrastructure (except through the composition root). |
| **Composition root** (server binary) | Configuration loading, adapter selection, dependency injection, startup validation. | Everything. | — |

### 4.2 Port and adapter: definitions

- A **port** defines the contract the application depends on. It is a trait in the application layer, expressed only in canonical domain types.
- An **adapter** implements a port. It translates between the port's canonical types and a specific technology or vendor.
- **Multiple adapters can implement the same port**: for example, `LiveMarketDataProvider` could be implemented by `simulated` today and by a licensed vendor later.
- **One provider may implement multiple ports**: a hypothetical broker could supply `InstrumentProvider`, `HistoricalDataProvider` and `LiveMarketDataProvider` adapters sharing one HTTP client and credential set.
- **Provider implementations are selected through configuration and dependency injection at startup** (§7).
- **Business services depend on port traits, never on concrete adapters.** Services hold `Arc<dyn Port>`; only the composition root names concrete types.

Bullion has two families of driven ports:

1. **Provider ports** (the five mandatory ports, §5): sources of market data and execution that may be replaced by external vendors.
2. **Supporting ports**: persistence repositories (`OrderRepository`, `LedgerRepository`, …), the units of work and `AccountPersistence` ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)), `Clock`, `MonotonicClock`, `IdGenerator`, `PasswordHasher`, `AccessTokens`, `SecretGenerator`, `CodeHasher`, `MarketClock`, `EmailSender`, `Background` (work that outlives its request, §9.2). These are ports mainly so the application stays testable with in-memory fakes. `EmailSender` also hides the email service, which is not chosen yet (OQ-085); until then a development adapter sends nothing and writes codes to a local file that Git ignores, never to a log (Confirmed, P3-D9). It must be impossible to select in a hosted deployment.

## 5. Provider ports

The port contracts below are described in prose and tables. The Rust traits are in `backend/crates/application/src/ports/`. The first three are **market-data ports**, open to external vendors; the last two are implemented by **Bullion-owned components** (§7.4).

### 5.1 `InstrumentProvider`

**Purpose:** supply reference data — companies, securities, listings, indices and the provider's own identifiers for each. Index constituents are added when OQ-090 is settled.

| Operation | Input | Output |
|---|---|---|
| `fetch_catalogue` | — | Canonical `CompanyRecord`s, `SecurityRecord`s (ISIN, share class), `ListingRecord`s (ISIN, exchange, symbol, series, tick size, lot size, status) and `ProviderKey`s, plus provenance. |
| `capabilities` | — | Supported exchanges, instrument types, whether incremental sync is supported. |

**Usage pattern:** the application does not query the provider per request. An `InstrumentSyncJob` (run at startup and on demand) calls `fetch_catalogue`, reconciles the result into Postgres (`companies`, `securities`, `instruments`, `provider_instrument_mappings`), assigns internal UUIDs to new entities and sets each security's primary listing. Securities are matched by ISIN and listings by ISIN + exchange, so UUIDs survive a provider change. Reads are served from Postgres through `InstrumentRepository`. This keeps search fast, keeps UUIDs stable across providers and lets the catalogue survive provider outages.

**Initial adapter `local`:** reads a version-controlled reference-data file (format decided in Phase 4) containing the 50 companies and their listings, prepared from official NSE/BSE reference files subject to their terms (OQ-030). The company list itself is deferred (OQ-082). The file records its source ([COMPLIANCE_AND_DATA.md §3](COMPLIANCE_AND_DATA.md)).

### 5.2 `HistoricalDataProvider`

**Purpose:** supply completed historical OHLCV candles.

| Operation | Input | Output |
|---|---|---|
| `get_candles` | Internal instrument ID (the adapter resolves its own key via the mapping), interval, `[from, to)` UTC range | `CandleSeries`: ordered candles + provenance + `is_complete` flags. |
| `capabilities` | — | Supported intervals, maximum lookback per interval, rate limits, whether volume is provided. |

**Initial adapter `synthetic`:** reads candles generated by the Bullion simulator and stored in `candles` ([MARKET_SIMULATION.md §5](MARKET_SIMULATION.md#5-historical-candle-generation)). The adapter shares simulation state with the live adapter (§5.6).

**Caching rule:** completed candles are immutable once produced, so `MarketDataService` may cache them (in-process; Postgres for external providers) keyed by `(instrument, interval, bucket_start)`. The in-progress candle is never cached from history; it comes from the live aggregator.

### 5.3 `LiveMarketDataProvider`

**Purpose:** supply streaming market updates.

| Operation | Input | Output |
|---|---|---|
| `subscribe` | Set of internal instrument IDs, channels (`quote`, `depth`) | An async stream of canonical `MarketEvent`s (`QuoteUpdate`, `DepthUpdate`, `ProviderStatus`). Dropping the stream ends the subscription; there is no separate `unsubscribe`. |
| `snapshot` | Instrument ID | Latest `Quote` and `Depth`, if the provider supports snapshots. |
| `capabilities` | — | Channels supported, depth levels, update model (`TICK` / `SNAPSHOT_INTERVAL`), maximum subscriptions, delay (real-time vs delayed). |

The provider feeds a single in-process **MarketDataHub** (§8). Clients never subscribe to providers directly; the hub subscribes upstream for the union of instruments the system needs. For the simulator, that is all instruments, because indices and portfolio valuation need them.

**Initial adapter `simulated`:** the live engine of the Bullion simulator ([MARKET_SIMULATION.md §6](MARKET_SIMULATION.md#6-live-quote-generation)).

### 5.4 `ExecutionProvider`

**Purpose:** decide how an accepted order is executed.

| Operation | Input | Output |
|---|---|---|
| `execute` | A validated `OrderIntent` (instrument, side, quantity, order type) and an `ExecutionContext` containing the reference quote. The quote is required. | `ExecutionOutcome`: `Filled(Fill{price, quantity, executed_at})`, always one full fill in the MVP, or `Rejected(code)`. A failure is `NotExecuted` or `OutcomeUnknown`; the second never becomes a rejected order (§11.3). Partial fills and asynchronous providers would extend this (future). |
| `capabilities` | — | Order types, products, partial-fill support, synchronous/asynchronous model. |

**Initial adapter `paper`:**
- **Depends explicitly on a canonical quote, supplied with each call.** `OrderService` reads the quote of the traded listing once from `QuoteSource` (an internal port implemented by the MarketDataHub's latest-quote cache), checks it, and passes that exact quote in `ExecutionContext`. The adapter holds no `QuoteSource` and cannot look up another price, so there is only one quote per order: the one checked, priced from and stored in `trades.reference_quote`. The adapter never learns which provider produced it.
- Fills buys at the best ask and sells at the best bid of the reference quote, for the full quantity (Proposed, OQ-022).
- Performs no I/O and holds no account state; it is a pure pricing decision given the quote. This keeps it inside the order transaction without making the port leak database concerns.

### 5.5 `AccountProvider`

**Purpose:** own virtual cash, holdings and account state.

It is one port made of three narrower traits, so that each service receives only the part it needs (Confirmed, OQ-095): `OrderAccountAccess` for `OrderService`, `AccountManagement` for registration and reset, and `AccountQueries` for plain reads.

| Operation | Input | Output |
|---|---|---|
| `open_account` (management) | The new-account store of an open registration transaction, the new account's IDs, initial capital | The active portfolio with its initial ledger credit, **not yet committed**. The caller commits. |
| `reset_portfolio` (management) | The locked account's `AccountStore`, expected active portfolio ID, initial capital, closing quotes of the open holdings | The new active portfolio (§11.7). |
| `get_balances` / `get_holdings` (queries) | Account ID and portfolio ID; both are needed to prove ownership | Canonical `Balances`, `[Holding]`. |
| `check_order` (order access) | The locked account's read-only `AccountReader`, portfolio ID, order intent, estimated cost | `Sufficient`, `InsufficientFunds` or `InsufficientHoldings`. It reserves nothing. Called with the account lock already held (§11.4). |
| `lock_for_order` (order access), `lock_for_management` (management) | Account ID | A new transaction with the account locked, owned by the caller, or `AccountBusy` / `NotFound`. These are the only ways for a service to lock an account ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)). |
| `capabilities` | — | `availability` (§6.5), `account_kind` (always `PAPER`), `currency` (`INR`), `max_active_portfolios` (1), and whether portfolio reset is supported. From Phase 3 to Phase 7 the provider is partly available: `portfolio_reset` is `false`, and order checks, holdings and reset are refused (Confirmed, P3-D3, OQ-098). |

**Initial adapter `virtual`** (first part built in M2 of Phase 3; order checks, holdings and reset follow in Phase 7)**:** Contains the account rules and no SQL. It obtains locked transactions from the `AccountPersistence` port, which PostgreSQL implements, hands them to the caller and never commits. Opening, reset and order checks receive only account data, with no access to orders, trades or `commit` ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)).

**Settlement is not part of this port.** The application-level `SettlementService` stores the trade, ledger entries, holding and portfolio changes in one transaction. The account provider never writes trades.

**Bullion is the authoritative source of truth for its paper-trading ledger.** (Confirmed)

**Future real-brokerage boundary.** With a real broker, the broker would be the source of truth for funds and holdings, and execution would be asynchronous. That is a separate bounded context. It **cannot** be introduced by setting `EXECUTION_PROVIDER` or `ACCOUNT_PROVIDER` to a broker's name:
- Real accounts would have a distinct `account_kind`, a distinct adapter, and would never share ledger tables, services or code paths that mutate paper accounts.
- `PortfolioService` calculations (WAC, P&L, valuation) operate on canonical `Holding` and `Trade` models, so they are reusable for either context. Only the source of those models changes.
- Real brokerage is out of scope and would require the regulatory work in [COMPLIANCE_AND_DATA.md §10](COMPLIANCE_AND_DATA.md#10-if-bullion-ever-expands-beyond-paper-trading).

### 5.6 Shared simulation state

`synthetic` (historical) and `simulated` (live) are two adapters over **one simulator component** holding one `SimulationState` per security and listing. History is generated from that state's past, and the live engine continues from the exact last generated price. This is the mechanism that prevents chart/quote discontinuity ([MARKET_SIMULATION.md §8](MARKET_SIMULATION.md#8-consistency-between-history-and-live-prices)). If either adapter is replaced, it no longer shares that state. Continuity between history and live prices is then checked by contract tests rather than guaranteed by construction, and the data-mode policy (§7.5) decides whether the combination may run.

## 6. Canonical models and normalisation

### 6.1 Rules (Confirmed)

1. The domain and API use only canonical models. Vendor symbols, IDs, timestamp formats, enums, error payloads and units are normalised **inside adapters**.
2. Every company, security and instrument has an **internal UUID** that never changes and is independent of any provider.
3. Provider-specific identifiers live in `provider_instrument_mappings` ([DATABASE_DESIGN.md §4.5](DATABASE_DESIGN.md)), keyed by `(provider_code, provider_instrument_key)`.
4. Company, security (ISIN) and listing are modelled separately. One company may have several securities; one security may have NSE and BSE listings with different exchange identifiers (for example, an NSE trading symbol and a BSE scrip code). Holdings belong to the security; orders and trades keep the listing ([DATABASE_DESIGN.md §3.1](DATABASE_DESIGN.md#31-company-security-listing-instrument-confirmed-oq-015)).
5. The frontend only communicates with Bullion's backend REST API and WebSocket.
6. Provider credentials remain on the backend.

### 6.2 Canonical market-data models

| Model | Fields (prices are whole paise; index values are hundredths of a point) |
|---|---|
| `Quote` | `instrument_id`, `ltp`, `change`, `change_pct`, `open`, `high`, `low`, `prev_close`, `volume`, `best_bid`, `best_bid_qty`, `best_ask`, `best_ask_qty`, `last_trade_qty`, `as_of`, `seq`, `provenance` |
| `Depth` | `instrument_id`, `bids[{price, quantity, orders}]`, `asks[...]` (best first), `as_of`, `seq`, `provenance` |
| `Candle` | `instrument_id`, `interval`, `bucket_start` (UTC), `open`, `high`, `low`, `close`, `volume`, `is_complete`, `provenance` |
| `MarketTick` | Internal to the simulator and hub: `instrument_id`, `price`, `quantity`, `at`. Not exposed initially. |
| `IndexValue` | `instrument_id` (index), `value`, `change`, `change_pct`, `open`, `high`, `low`, `prev_close`, `as_of`, `provenance` |
| `MarketStatus` | `exchange`, `session` (`PRE_OPEN`/`OPEN`/`CLOSED`), `trading_date`, `demo_mode`, `next_transition_at` (null in demo mode) |

`seq` is a per-instrument, per-channel monotonically increasing sequence assigned by the MarketDataHub (not by the provider), so the client-facing sequence semantics do not depend on the provider.

### 6.3 Source types

The six data categories required in [COMPLIANCE_AND_DATA.md §2](COMPLIANCE_AND_DATA.md#2-data-categories) map to one enum used everywhere:

| `source_type` | Meaning | `is_simulated` |
|---|---|---|
| `REAL_REFERENCE` | Real company/listing information. | `false` |
| `REAL_HISTORICAL` | Licensed historical market data. | `false` |
| `REAL_LIVE` | Licensed live or delayed market data. | `false` |
| `SYNTHETIC_HISTORICAL` | Generated historical candles. | `true` |
| `SIMULATED_LIVE` | Simulated quotes, depth, index values. | `true` |
| `PAPER_EXECUTION` | Simulated execution of a user order. | `true` |

### 6.4 Provenance object

```json
{
  "source_type": "SIMULATED_LIVE",
  "is_simulated": true,
  "provider": "bullion-simulator",
  "delay_seconds": 0,
  "as_of": "2026-12-18T05:01:12.250Z",
  "freshness": "FRESH"
}
```

- `provider` is a stable Bullion-assigned provider code, never a vendor's internal name for itself.
- `as_of` is when the provider last confirmed the value, not when the price last changed. A quiet but healthy listing is `FRESH`.
- `delay_seconds` is `0` for real-time and simulated data, and the provider's stated delay for delayed data.
- `freshness` ∈ `FRESH` | `STALE` | `UNKNOWN` | `NOT_APPLICABLE`. `NOT_APPLICABLE` is used for records that cannot go stale: completed candles, reference data and executions. `REAL_LIVE` and `SIMULATED_LIVE` records never use it, and every other `source_type` uses nothing else; `Provenance` refuses any other pair. For quotes, depth and indices it is computed by the backend from `as_of`, the configured threshold and the market session (§12, item 4). Outside market hours a closing quote is `FRESH` but `MarketStatus.session = CLOSED`.

### 6.5 Capability differences

Providers differ in channels, depth levels, intervals, lookback and update models. Handling rules:

1. Every provider port exposes `capabilities()`. It includes `availability`: `AVAILABLE`, or `UNAVAILABLE` with a reason (Confirmed, OQ-092). **Capabilities state what works now, never what is planned.** An adapter that is only a stub reports `UNAVAILABLE` / `NOT_IMPLEMENTED` and lists no channels, intervals, order types or other features, and its data operations return `ProviderError` of kind `Unsupported`. It still declares its kind of data, because the data-mode policy needs it.
2. Startup validation (§7.3) fails fast on combinations the application cannot run with (for example, `paper` execution with a working live provider that has no bid/ask).
3. At runtime, `MarketDataService` degrades explicitly rather than inventing data. For example, a request for an unsupported interval returns `422 INTERVAL_NOT_SUPPORTED`, and a request for depth from a provider without depth returns `422 DEPTH_NOT_AVAILABLE`. Unsupported features never fall back to simulated data in a real-data deployment, or the reverse.
4. `GET /api/v1/meta/capabilities` exposes the effective capabilities so the app can hide unsupported features ([API_SPECIFICATION.md §5.1](API_SPECIFICATION.md#51-health-and-meta-public)).

### 6.6 Primary listing

A security's primary listing supplies its valuation price and its index contribution. It is the NSE listing if there is one, otherwise the BSE listing, so a BSE-only security is always covered ([DATABASE_DESIGN.md §4.2.1](DATABASE_DESIGN.md#421-primary-listing-policy-confirmed-oq-081)). It never changes in response to a stale quote. Orders do not use it: they execute at the quote of the listing the user chose, on any exchange where the security is listed.

## 7. Provider selection and dependency injection

### 7.1 Configuration

```env
MARKET_DATA_MODE=simulated
INSTRUMENT_PROVIDER=local
HISTORICAL_DATA_PROVIDER=synthetic
LIVE_MARKET_DATA_PROVIDER=simulated
EXECUTION_PROVIDER=paper
ACCOUNT_PROVIDER=virtual
```

These are the defaults. The accepted values are:

| Setting | Accepted |
|---|---|
| `MARKET_DATA_MODE` | `simulated`, `real` |
| `INSTRUMENT_PROVIDER` | `local` |
| `HISTORICAL_DATA_PROVIDER` | `synthetic`, `none` |
| `LIVE_MARKET_DATA_PROVIDER` | `simulated`, `none` |
| `EXECUTION_PROVIDER` | `paper` |
| `ACCOUNT_PROVIDER` | `virtual` |

**No real provider exists yet, so `MARKET_DATA_MODE=real` always fails startup** (§7.5).

**Rules for every setting (Confirmed 2026-12-25, M5 plan)**
- Only a variable that is **not set** gets its default. An empty value is an error.
- A value must match exactly. Nothing is trimmed, and capital letters are not converted.
- All invalid settings are reported together. A message names the setting and the accepted values, **never the rejected value**, because it may be a misplaced secret.
- A misspelled variable **name** cannot be detected. The startup summary therefore shows every setting in use and whether it was set or is the default.
- The server reads the environment only and loads no `.env` file. The one in the repository root is for Docker Compose and the npm scripts. `npm run backend` starts the server with the settings that it needs from there, and without the password of the migration role.

Server settings (Confirmed, OQ-093). Every setting except the password and the two keys is optional and has a default suitable for local development.

| Setting | Default | Notes |
|---|---|---|
| `HTTP_BIND_ADDR` | `127.0.0.1:8080` | Address and port the server listens on. See below. |
| `DATABASE_PORT` | `5432` | The address is always `127.0.0.1` ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#connection)) |
| `DATABASE_NAME` | `bullion` | Letters, digits, `_` and `-` |
| `DATABASE_PASSWORD` | None, required | Of the role `bullion_app`. The summary shows only `(hidden)`. |
| `EMAIL_SENDER` | `none` | `dev-file` only in a debug build with the feature `dev-email` ([ADR-0010](adr/0010-security-policy.md#development-email-oq-101)) |
| `ACCESS_TOKEN_SIGNING_KEY` | None, required | `npm run auth:keys` makes one for local development. Secret, shown only as `(hidden)`, like the next two ([ADR-0010](adr/0010-security-policy.md#keys)) |
| `ACCESS_TOKEN_EXTRA_PUBLIC_KEYS` | None | Only during a key rotation |
| `EMAIL_CODE_HMAC_KEY` | None, required | Also with `EMAIL_SENDER=none` (M6-13). Must differ from the signing key. |
| `LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug` or `trace` |
| `LOG_FORMAT` | `text` | `json` for hosted deployments |

`LOG_LEVEL` applies to the Bullion crates. Libraries never log below `warn`, because their detailed output can contain what a client sent. `RUST_LOG` has no effect.

**Bind address.** The right value depends on where the process runs:

| Where | `HTTP_BIND_ADDR` | Why |
|---|---|---|
| Directly on the developer's computer | `127.0.0.1:8080` (default) | Reachable only from that computer. The Android emulator reaches it at `10.0.2.2:8080`; a USB-connected phone through `adb reverse tcp:8080 tcp:8080`. |
| In a container | `0.0.0.0:8080`, set in the image | Inside a container, `127.0.0.1` means the container itself, so a published port would reach nothing. |

Listening on `0.0.0.0` in a container does not expose the service by itself; the published port does. A local Compose file publishes it as `127.0.0.1:8080:8080`, so other machines on the network cannot reach it. The backend image is built in Phase 10.

Provider-specific settings use a prefix per provider, for example `SIMULATOR_SEED`, `SIMULATOR_TICK_INTERVAL_MS`, or a hypothetical `VENDORX_API_KEY`. Secrets come only from the environment or a secret store ([COMPLIANCE_AND_DATA.md §7](COMPLIANCE_AND_DATA.md#7-secrets-management)).

### 7.2 Composition root

```mermaid
flowchart LR
    cfg[Config: env + defaults] --> root[Composition root<br/>server binary]
    root -->|INSTRUMENT_PROVIDER=local| ip[LocalInstrumentAdapter]
    root -->|HISTORICAL_DATA_PROVIDER=synthetic| hp[SyntheticHistoryAdapter]
    root -->|LIVE_MARKET_DATA_PROVIDER=simulated| lp[SimulatedLiveAdapter]
    root -->|EXECUTION_PROVIDER=paper| ep[PaperExecutionAdapter]
    root -->|ACCOUNT_PROVIDER=virtual| ap[VirtualAccountAdapter]
    hp --- simcore[(Shared simulator core)]
    lp --- simcore
    ip & hp & lp & ep & ap --> policy{{"ApprovedProviders:<br/>data-mode policy"}}
    policy --> services[Application services]
    policy --> hub[MarketDataHub]
    hub -->|QuoteSource| services
    services --> state[AppState: services only]
```

- The root matches each configuration value to a constructor. The match has no wildcard, so the compiler points out a value without an adapter. Unknown values abort startup with a clear error. `HISTORICAL_DATA_PROVIDER` and `LIVE_MARKET_DATA_PROVIDER` also accept `none` in `REAL` mode (§7.5).
- `EXECUTION_PROVIDER` and `ACCOUNT_PROVIDER` accept only `paper` and `virtual`. The settings exist so that the wiring is uniform, not as a route to real trading.
- **Fakes are never selectable.** No setting names one, and the server is built without them ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#what-the-tests-prove)). Tests inject them in code.
- **Constructors perform no I/O.** An adapter that must connect does so later, because the data-mode policy runs only after all adapters are made. Reading the recorded data mode does not break this rule: the composition root connects to the database itself, before it makes any provider adapter ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md)).
- **`ApprovedProviders` is the only form in which providers can be used** (Confirmed 2026-12-25). Its one constructor applies the data-mode policy (§7.5), and its contents are private, so nobody can skip the policy or exchange a provider afterwards. Whatever uses a provider must take it from there, never as a separate parameter from the composition root.
- **The interface layer receives services, never ports** (Confirmed 2026-12-25). A handler with an `AccountProvider` could lock an account without the responsible service, against [ADR-0008](adr/0008-unit-of-work-and-account-lock.md).
- Adapters that share a provider (such as `synthetic` + `simulated`, or a future vendor's three adapters) are built from one shared provider client or core.
- Services receive `Arc<dyn Port>`. This means dynamic dispatch, which is negligible next to I/O and keeps generic parameters out of every service signature.

### 7.3 Startup validation

The order is: read the settings, connect to the database, check its schema, read its data mode, make the adapters, apply the data-mode policy (item 5), check paper trading (item 2), record the data mode if there was none. Any failure prints the reasons to standard error and ends the process with exit code 1; nothing is served. The last step is to open `HTTP_BIND_ADDR`; an address that cannot be used is reported in the same way. Only then is anything written to standard output. Items 1, 2 and 5 exist since M5 of Phase 2, the database since M1 of Phase 3. The others arrive with the instrument master, the simulator and the API.

**The database (Confirmed 2026-12-27, P3-D1, P3-D2, P3-D7).** The server does not start if the database is unavailable, or if its migrations are not exactly those of the server. It never applies migrations itself; `npm run db:migrate` does. If the database is lost later, `/ready` answers `503` within ten seconds, and `200` again once it is back. See [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md).

1. Each configured adapter constructs successfully (credentials present). If it must be reachable, that is checked after the data-mode policy, when it connects.
2. Capabilities are compatible: `paper` requires a live provider with `best_bid/ask`. If the live provider is `none` or reports `UNAVAILABLE`, the server starts and trading is reported as unavailable (§7.5, §7.6). A live provider that works but has no bid/ask is refused; charts require the historical provider to support the intervals in the API contract, or the API reports the gap through capabilities.
3. Every listing in the instrument master has a mapping for every configured market-data provider. Listings without a mapping are marked `data_unavailable` and excluded from subscriptions, and a warning is logged.
4. The configured session mode, seed and parameters match the database's active simulation run ([MARKET_SIMULATION.md §9.2](MARKET_SIMULATION.md#92-demo-mode-proposed-oq-073)).
5. The data-mode policy accepts the configured providers and the database (§7.5).

**After the start** (Confirmed, OQ-096), the summary of settings and features is printed. With `LOG_FORMAT=json` it is one log line instead, so that standard output contains only JSON. The address in the `listening` line is the real one, also when the setting ends in port 0.

**Connections and stopping** (Confirmed, OQ-096). `server/src/serve.rs` accepts the connections itself instead of using `axum::serve`, which has no time limit for headers or for stopping.

| Event | What happens |
|---|---|
| The headers of a request are not complete after 10 s, or a connection sends nothing for 10 s | The connection is closed without a response |
| First Ctrl-C or `SIGTERM` (on Windows, Ctrl-C or Ctrl-Break) | `/ready` answers `NOT_READY`, new connections are refused at once, and running requests may finish |
| No request is running any more | Exit code 0 |
| 8 s have passed, or a second signal arrives | Whatever is left is ended; exit code 1 if a request was cut off. Docker ends a container after 10 s. |

**Work of its own.** Besides serving requests, the server checks the database every five seconds and removes old records once an hour (M7-10, [ADR-0010](adr/0010-security-policy.md#removing-old-records)). The first request to stop also ends a running clean-up: its unfinished batch is rolled back unless its commit has already arrived, and the exit code does not change.

Because new connections are refused at once, only a request that is already on an open connection can still see `NOT_READY`. The number of connections is not limited yet; that belongs to the hosting work in Phase 10.

### 7.4 What can be replaced, and what cannot

| Group | Ports | Guarantee |
|---|---|---|
| **Market data** | `InstrumentProvider`, `HistoricalDataProvider`, `LiveMarketDataProvider` | Each has its own contract and adapter, and can be replaced without rewriting the mobile app, core domain logic or public API/WebSocket contracts. |
| **Paper trading** | `ExecutionProvider` (`paper`), `AccountProvider` (`virtual`) | Bullion-owned. They consume canonical quotes and behave identically whichever market-data providers are configured. They are not expected to be swapped for a vendor. |
| **Real brokerage** | None today | **No replacement guarantee.** A separate bounded context with its own sources of truth, needing new services, tables, API surface, security work and legal review (§5.5). |

**All five interfaces are independent.** Replacing one adapter never requires replacing another. An adapter knows nothing about which others are configured. Whether a *combination* may run is decided in one place, by the data-mode policy (§7.5).

The market-data guarantee has limits. It holds for capabilities the canonical models already express; a new kind of data needs a reviewed model extension. It covers code, not data rights: a licence and the restrictions in [COMPLIANCE_AND_DATA.md §4](COMPLIANCE_AND_DATA.md#4-market-data-licensing-and-redistribution) still apply. A provider with fewer capabilities reduces features visibly (§6.5).

| Replacement | Required work | Unchanged |
|---|---|---|
| `synthetic` → licensed historical API | New adapter; mapping rows for the vendor's keys; configuration; the contract-test suite; licence and attribution review. In `REAL` mode; the live provider may be real or `none`. | Mobile app, domain, services, API/WS contracts, portfolio maths. |
| `simulated` → licensed live provider | New adapter (vendor stream → `MarketEvent`) with its own reconnection handling; mappings; contract tests; licence and regulatory review. In `REAL` mode; the historical provider may be real or `none`. | Same as above. The hub, client protocol and paper executor are unchanged, because they consume canonical quotes. |
| `local` → external instrument master | New adapter; the sync job reconciles securities by ISIN and listings by ISIN + exchange; mappings added. | Instrument and security UUIDs, watchlists, holdings. |

**Provider-swap rule:** a pull request that replaces a market-data provider and touches files outside its adapter module, the composition root, configuration, mappings or tests is a design smell and must be justified in review.

### 7.5 Data-mode policy

**Confirmed (OQ-075):** the provider interfaces stay independently replaceable, while a central policy prevents real and simulated market data from being mixed. The mechanism below is Confirmed (2026-12-25, M5 plan) and implemented, except where a later phase is named.

The policy is one pure function in the application layer, `check_data_mode`. `ApprovedProviders::approve` applies it at startup, before anything is served, and is the only way to use providers (§7.2). Its inputs are:
- the configured mode, `MARKET_DATA_MODE=simulated | real` (default `simulated`, the only mode in the initial release);
- the kind of data each market-data adapter declares in `capabilities()`: simulated or real;
- the mode recorded in the database, or "not recorded" for a new database. The first server that starts records its mode.

A pair is also refused if its kind of data does not match the configured mode, for example two simulated providers in `REAL` mode. In full: with two modes, three possibilities for each feed and three for the database, 8 of the 54 combinations are allowed. A test lists them.

| Historical | Live | Result |
|---|---|---|
| Simulated | Simulated | Allowed in `SIMULATED` mode. Either may be replaced by another simulated adapter. |
| Real, vendor A | Real, vendor A or B | Allowed in `REAL` mode. Either may be replaced on its own. |
| Real | `none` | Allowed in `REAL` mode. Charts work; live quotes, depth, indices and paper trading are reported as unavailable. |
| `none` | Real | Allowed in `REAL` mode. Quotes and trading work; past candles are reported as unavailable. |
| Real | Simulated | **Refused** |
| Simulated | Real | **Refused** |
| `none` | `none` | **Refused** in every mode: there would be no market data at all. |
| `none` | Simulated | **Refused.** `none` is accepted only in `REAL` mode. |
| Simulated | `none` | **Refused**, for the same reason. |

- **No forced joint replacement.** Setting a provider to `none` switches that feature off visibly, so real sources can be introduced one at a time without filling the gap with simulated data.
- **Refusal is loud.** Startup stops with an error naming the provider that does not match the mode. There is no fallback and no setting that overrides the policy.
- **Checked again while running (Phase 6).** The hub and `MarketDataService` drop any record whose provenance does not match the mode, and log an error. A mislabelled adapter therefore cannot slip through.
- **Outside the policy:** `InstrumentProvider`, because reference data contains no prices, and `ExecutionProvider` and `AccountProvider`, because paper execution is always simulated and is always labelled so, whatever the quotes are.
- **Stored data.** The database records its mode, because old candles and portfolios keep the kind of prices they were built on. Changing adapters within a mode keeps the database; changing the mode needs a separate one.

### 7.6 Feature availability and readiness

**Confirmed (OQ-092).** One pure function in the application layer turns the adapters' capabilities into the state of each feature. `/ready` uses it from Phase 2, and `meta/capabilities` will use the same function in Phase 6, so they cannot disagree.

| Feature | Available when |
|---|---|
| `INSTRUMENTS` | The instrument provider is available |
| `HISTORICAL_DATA` | The historical provider is available |
| `LIVE_QUOTES`, `MARKET_DEPTH` | The live provider is available and supports the channel |
| `TRADING` | Live quotes with bid/ask, the execution provider and the account provider are all available |

Reasons for `UNAVAILABLE`: `NOT_IMPLEMENTED` (stub), `DISABLED` (`none`), `NOT_SUPPORTED` (the provider lacks it), `STARTING` (for example the simulator catching up), `DEPENDENCY_UNAVAILABLE` (something it needs is unavailable).

**Server readiness is a separate question.** The server is ready when it can answer the endpoints it has. A missing feature does not make it unready, and being ready never implies that market data or trading works ([API_SPECIFICATION.md §5.1](API_SPECIFICATION.md#51-health-and-meta-public)).

## 8. WebSocket architecture

```mermaid
flowchart LR
    prov[LiveMarketDataProvider<br/>simulated] -->|MarketEvent stream| hub
    subgraph hub[MarketDataHub]
        norm[Sequence assignment<br/>+ provenance + freshness]
        cache[Latest-state cache<br/>quote and depth per instrument]
        agg[Live candle aggregator]
        bc[Per-instrument broadcast channels]
        norm --> cache --> bc
        norm --> agg
    end
    agg -->|completed 1m candles| db[(candles)]
    cache -->|QuoteSource| exec[OrderService]
    cache --> idx[Index calculator]
    bc --> c1[Connection task A]
    bc --> c2[Connection task B]
    c1 -->|conflating outbound queue| ws1((Client A))
    c2 --> ws2((Client B))
```

**Components (Proposed)**

- **MarketDataHub** — a single Tokio task family that consumes the provider stream, assigns `seq`, attaches provenance, updates the latest-state cache, feeds the candle aggregator and publishes to a per-instrument broadcast channel.
- **Latest-state cache** — a concurrent map `instrument_id → (Quote, Depth)`. It is the snapshot source for new subscribers, the `QuoteSource` from which `OrderService` takes the quote of the traded listing for paper execution and the price source for portfolio valuation (quote of the primary listing).
- **Connection task** — one per client socket. It holds the client's subscription set and an outbound queue, and runs a reader and a writer.

### 8.1 Backpressure and slow clients

1. **Conflation.** The outbound queue keeps at most one pending message per `(channel, instrument)`. A newer quote replaces an unsent older one, so a slow client receives the latest state rather than a growing backlog. Quotes are state, not events, so dropping intermediate states is correct.
2. **Broadcast lag.** If a connection task falls behind a broadcast channel (Tokio `broadcast` reports `Lagged`), the task discards the lag and re-sends a snapshot from the cache with the current `seq`.
3. **Bounded resources.** Maximum subscriptions per connection (Proposed 100), maximum inbound message size, per-connection inbound rate limit.
4. **Eviction.** If the writer cannot flush for longer than a threshold (Proposed 30 s), the server closes with code `4008` (`SLOW_CONSUMER`). The client reconnects and resynchronises.

### 8.2 Reconnect and resynchronisation

On (re)connect the client authenticates, re-subscribes and receives a fresh **snapshot** per subscription. Every update carries `seq` and the **full current state** (not a delta), so a gap caused by conflation is harmless: the client accepts any frame whose `seq` is higher than the last one it applied, and discards older or duplicate frames. A client that keeps state derived from every update re-subscribes on a gap to obtain a new snapshot. Clients reconnect with exponential backoff and jitter. The message contract and its required tests are in [API_SPECIFICATION.md §7](API_SPECIFICATION.md#7-websocket-api).

### 8.3 Scaling note

The hub is in-process. Running more than one backend instance would require cross-instance fan-out. That is the primary justification for introducing Redis pub/sub (or similar) later (§15). Until then, one instance is the deployment model.

## 9. Authentication boundaries

Decision records: [ADR-0006](adr/0006-authentication-and-sessions.md), and [ADR-0010](adr/0010-security-policy.md) for the exact rules and numbers. Items marked † are Proposed; the rest are Confirmed (OQ-010, OQ-011, OQ-012, P3-D11).

- **Identity** (`users`, credentials, sessions) is handled by the authentication services and is unrelated to `AccountProvider`.
- **Registration** uses email and password, and signs the user in at once. Passwords are hashed with Argon2id. The user must declare that they are 18 or older; no date of birth is collected (OQ-044, ⚖ Review). The version of the accepted notice and the time are recorded (P3-D10).
- **Email verification** is required before a user can place paper trades. The user types a **six-digit code** sent to their address (Confirmed, OQ-086; rules in §9.2). An unverified user can sign in, browse, use watchlists and preview orders; `POST /orders` returns `403 EMAIL_NOT_VERIFIED` and stores nothing.
- **Password reset** goes through the registered email, with a code handled in the same way but for its own purpose (M3-5). A successful reset revokes every session, and no login with the old password that runs at the same time leaves a session behind (M6-2).
- **Access token:** a JWT signed with **Ed25519**, valid for **15 minutes**, with `iss`, `aud`, `sub` (user), `sid` (session), `jti`, `iat` and `exp`, and with `alg` = `Ed25519`, `kid` and `typ` in its header. The verifier has one fixed algorithm. A token that names another one, also by the older name `EdDSA`, is refused. The content is signed, not encrypted.
- **Signing key:** the private key exists only on the backend, from the secret store. It is never in the mobile app, the repository or a build artefact. The app treats tokens as opaque and needs no key.
- **Session (sliding):** each login creates one. It expires 30 days after the login or the **last successful refresh**, whichever is later. A device used at least once every 30 days stays signed in; one left unused for longer must sign in again.
- **Refresh token:** a 256-bit random opaque value, stored only as a SHA-256 hash and **replaced on every use**. Presenting one that was already used is treated as theft: the whole session is revoked and an audit event written.
- **Several devices:** a user can be signed in on any number of Android devices with the same credentials. Each has its own session, so signing out of one, or losing one, does not affect the others. Users can list their sessions and revoke any single device.
- **Logout** revokes the current session. The session list and revoking another session also need the caller's own session to be live, because an access token outlives its session (M5-5).
- **How fast revocation works:** refresh stops at once and the session's WebSocket is closed. An access token already issued stays valid until it expires, at most 15 minutes, because it is verified without a database lookup.
- **Refresh races (Confirmed 2026-12-30, M5-1, M5-2):** a client sends one refresh at a time for each session, because a second one with the same token counts as theft and ends the session. If the outcome of a refresh is unknown or no answer arrives, the client never sends the old token again: it deletes its tokens, and the user signs in. The server neither repeats such a refresh nor writes anything else to resolve it. The old session may stay active until the user ends it or it expires. The rules and their reasons are in [ADR-0006](adr/0006-authentication-and-sessions.md#rules-for-clients).
- **Authorisation:** every resource is scoped to the authenticated user. Services receive the `UserId` from the extractor and repositories filter by it. Resource IDs from clients are never trusted for ownership (a request for another user's order returns `404`).
- **WebSocket auth†:** the client sends an `auth` message with the access token as its first frame, and a new one before the token expires (OQ-068). Tokens are not placed in URLs, because URLs appear in logs.
- **Mobile storage:** tokens are kept in Android's secure storage, never in plain storage. Expo SecureStore is the candidate†, decided in Phase 8.

- **No upper limit on session length.** A session refreshed regularly has no fixed end. The safeguards are reuse detection, the session list, per-device revocation, and password reset, which ends every session.

### 9.1 Using several devices

The backend holds the only authoritative copy of the account, portfolio, orders and watchlists. Apart from display settings, a device keeps nothing that cannot be fetched again, so losing or replacing a phone loses nothing except its login.

- After any change, the backend sends an `account_event` over WebSocket to all of the user's connected devices ([API_SPECIFICATION.md §7.3](API_SPECIFICATION.md#73-server--client-frames)). They refetch what changed over REST.
- The event is a hint, not the data. A device also refetches when it starts, returns to the foreground or reconnects, so a missed event only delays an update.
- Orders from two devices are serialised by the account lock (§11.1). The second sees the balance left by the first.
- An order names the portfolio it is for. If another device has reset the portfolio meanwhile, the order is refused with `409 PORTFOLIO_NOT_ACTIVE` instead of trading in the new one.

### 9.2 Email codes

Six digits give only a million possibilities, so the limits around the code provide the security. The numbers are Confirmed (OQ-100); the reasons and the remaining risk are in [ADR-0010](adr/0010-security-policy.md#email-codes). The rules exist in `domain` since M3, storing and sending since M6.

| Rule | Value |
|---|---|
| Expiry | 10 minutes |
| Resend cooldown | 60 seconds between emails |
| Emails per user | 3 per hour, 10 per day, both purposes together. Not per address: after a deletion, the same address starts again (OQ-112). |
| Wrong attempts for a user and purpose | 5 in 15 minutes and 20 in 24 hours, across all codes. A new code does not reset them; deleting the user and registering again does (OQ-112). |
| Resets caused by one network for one user | 5 emails and 10 wrong codes in 24 hours, silently (Confirmed, M6-1). So one network cannot use up the daily allowance of somebody else. What remains is OQ-109. |
| Use | Once. A new code voids the previous one. |

- Codes come from a cryptographically secure random generator and are treated as text, so leading zeros are kept.
- Only a keyed hash (HMAC) is stored. It covers the user and the purpose, so a verification code cannot be used to reset a password. Comparison takes constant time.
- Codes and attempts are checked with the row of the user locked. Each wrong attempt is counted and committed before the reply is sent, so parallel guesses cannot get around the limit.
- Codes never appear in logs, error messages, audit entries or API responses. The HMAC key is a backend secret.
- **Sending happens in the background (Confirmed, M6-6).** The request hands its open transaction and the email to a task, which commits, reports the result and sends only after a confirmed commit, never twice. A client that leaves loses no email. At most 100 such places exist and 4 run at once; without a free one nothing is changed. The email itself can be lost, and then the user asks again. All cases are in [ADR-0010](adr/0010-security-policy.md#emails-in-the-background).
- Without an email service, `password/forgot` and "send another code" answer `503 EMAIL_UNAVAILABLE` to everyone (M6-8).
- **Development only (Confirmed, P3-D9):** an `EmailSender` adapter may write the codes to a local file that Git ignores, so that a developer can verify an address by hand. Production cannot activate it: six safeguards, checked by CI on the release program, keep it out (OQ-101, [ADR-0010](adr/0010-security-policy.md#development-email-oq-101)).

## 10. Data flows

### 10.1 Order placement (MVP market order)

```mermaid
sequenceDiagram
    autonumber
    participant App
    participant API as HTTP handler
    participant OS as OrderService
    participant DB as Postgres (unit of work)
    participant MD as MarketClock + QuoteSource
    participant EX as ExecutionProvider (paper)
    participant AC as AccountProvider (virtual)
    participant SS as SettlementService

    App->>API: POST /orders + Idempotency-Key
    API->>API: authenticate, check verified email, validate shape, hash request
    API->>OS: place_order(user, cmd, key, hash)
    OS->>AC: lock_for_order(account)
    AC->>DB: BEGIN, SELECT account FOR UPDATE
    AC-->>OS: locked transaction, now owned by OrderService
    Note over OS,DB: a concurrent duplicate waits here
    OS->>DB: look up (account, key)
    alt key found, same hash
        OS->>DB: ROLLBACK
        OS-->>App: 200 + original order
    else key found, different hash
        OS->>DB: ROLLBACK
        OS-->>App: 422 IDEMPOTENCY_KEY_REUSED
    else key not found
        OS->>DB: check named portfolio is active
        OS->>MD: read market session
        OS->>DB: INSERT order (RECEIVED, key, hash, session) + event
        OS->>MD: tradability, latest quote
        OS->>EX: execute(intent, context with that quote)
        EX-->>OS: Filled(price, qty)
        OS->>OS: compute seven charges (domain)
        OS->>AC: check funds or holding of the security
        alt all checks pass
            OS->>SS: settle (same transaction)
            SS->>DB: trade, charges, ledger, holding, portfolio
            OS->>DB: UPDATE order FILLED + event
        else business rule fails
            OS->>DB: UPDATE order REJECTED + event
        end
        OS->>DB: COMMIT
        OS-->>App: 201 + order
    end
```

A business rejection (market closed, stale quote, insufficient funds) still persists the order as `REJECTED` with a reason code, so rejections appear in history and repeated submissions with the same key are idempotent. Errors in the request itself (malformed body, unknown instrument, unverified email, a portfolio that is no longer active) return `4xx` without creating an order or using up the key. The session is read before the insert because the order row records it. The checks may stop before execution (for example when the market is closed); the diagram groups them for readability. If execution has an unknown outcome, or settlement or any repository call fails, everything is rolled back and no order is stored.

### 10.2 Market data to client

Provider → hub (seq, provenance, freshness) → cache + aggregator + broadcast → connection task (conflation) → client. Completed 1-minute candles are persisted by the aggregator, so later history requests include them.

### 10.3 Chart request

`GET /instruments/{id}/candles` → `MarketDataService` → `HistoricalDataProvider.get_candles` for completed buckets + the aggregator's in-progress candle → a merged, ordered series. The client then applies live quote updates to the last candle.

## 11. Concurrency and transactional integrity

### 11.1 Preventing overdraw (MVP-required)

- All money-moving work for an account, including portfolio reset, runs inside **one Postgres transaction** that begins with `SELECT … FROM accounts WHERE id = $1 FOR UPDATE`. Concurrent orders on the same account serialise on that row lock. Orders on different accounts proceed in parallel.
- Funds are checked **after** the lock is acquired, against the locked balance.
- Defence in depth: `CHECK (cash_balance_paise >= 0)` on `portfolios` and `CHECK (quantity >= 0)` on `holdings`. A logic bug produces a failed transaction, not a negative balance.
- The lock is part of the unit of work's type: financial repositories exist only on a unit of work whose account is locked or newly created, and the lock is released only when the transaction ends ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md)).
- Transactions are short: no network I/O inside them. The quote comes from the in-memory cache, and paper execution is pure computation.
- Isolation level: `READ COMMITTED` plus explicit row locks is sufficient and avoids serialisation-failure retries. `SERIALIZABLE` was considered and rejected as unnecessary for this access pattern.

### 11.2 Atomicity (MVP-required)

Order insert, state transitions, trade, charge breakdown, ledger entries, holding update and portfolio update commit or roll back together. The `portfolios.cash_balance_paise` column is a cached projection of the ledger; an integrity check (test and periodic job) asserts that it equals the sum of the portfolio's ledger entries. The tests exist since M2 of Phase 3. Whether PostgreSQL should enforce it as well is OQ-104.

### 11.3 Order lifecycle

```mermaid
stateDiagram-v2
    [*] --> RECEIVED
    RECEIVED --> REJECTED: validation / market closed / stale quote / insufficient funds or holdings
    RECEIVED --> FILLED: paper execution + settlement committed
    REJECTED --> [*]
    FILLED --> [*]

    state "Future states (not MVP)" as future {
        OPEN
        PARTIALLY_FILLED
        CANCELLED
        EXPIRED
    }
```

| State | Meaning | MVP |
|---|---|---|
| `RECEIVED` | Persisted inside the transaction; transient. Never committed as a resting state in the MVP. | Yes |
| `REJECTED` | Terminal. Has a `rejection_code`. | Yes |
| `FILLED` | Terminal. Has exactly one trade in the MVP. | Yes |
| `OPEN`, `PARTIALLY_FILLED`, `CANCELLED`, `EXPIRED` | For limit/stop orders and partial fills. Once open orders exist, a portfolio reset moves them to `CANCELLED`. | Future |

Transitions are enforced by the domain state machine; any other transition is a programming error. Every transition writes an `order_events` row. Times are supplied by the caller. Because the system clock can step backwards, neither an event's time nor its UUIDv7 proves the sequence; the chain of `from_status` and `to_status` does.

### 11.4 Idempotency (MVP-required)

`POST /orders` requires an `Idempotency-Key` header: a UUID the client generates once per user intent and reuses on every retry of that intent. The key and a hash of the canonical request are stored on the order row itself, under `UNIQUE (account_id, client_order_id)`.

**Algorithm.**
1. Authenticate, validate the request shape, compute the request hash. No database state is relied on yet.
2. `BEGIN`, then lock the account row.
3. **Look up the key while holding the lock.**
4. Found with the same hash → roll back and return the stored order (`200`, `Idempotent-Replayed: true`). Found with a different hash → roll back and return `422 IDEMPOTENCY_KEY_REUSED`.
5. Not found → check that the named portfolio is active (`409 PORTFOLIO_NOT_ACTIVE` if not, storing nothing), read the market session, insert the order with its key, hash and session, then validate and process it.
6. `COMMIT`. The key, the order and all its effects become visible together.

**Why the lookup is inside the lock.** If it ran before, two identical requests could both see "no such key", and the second would carry that outdated answer past the lock. Inside the lock, the second request cannot look until the first has committed or rolled back. This relies on `READ COMMITTED`, where each statement sees data committed before it starts. Under `REPEATABLE READ` the snapshot could predate the first commit, so the isolation level must not be raised without revisiting this design. A lookup before the lock is allowed only as an optimisation that returns early on a hit; a miss there proves nothing.

| Situation | Outcome |
|---|---|
| Concurrent duplicates | The second waits for the account lock, then finds the committed order and returns it. One order, one trade. |
| First attempt rolls back (crash, database error) | Nothing is stored, including the key. The waiting duplicate, or a later retry, processes the order as new. |
| Connection lost during `COMMIT` | The outcome is unknown. The server returns `503` and does not re-execute. The client retries with the **same key** and gets the stored order if the commit succeeded, or a first execution if it did not. |
| Business rejection | Committed as a `REJECTED` order, so a retry returns the same rejection. A new attempt by the user needs a new key. |
| Unique-constraint violation | Should not happen while every path takes the lock. If it does, the transaction rolls back and the request is retried once from step 2, where it finds the row. The constraint is the final protection, not the normal path. |
| Retry arriving after a portfolio reset | The key is unique per account, so the original order is found and returned. It does not trade in the new portfolio. |
| Lock wait exceeds the timeout (Proposed 3 s) | Roll back; `503 ACCOUNT_BUSY` with `Retry-After`. Retry with the same key. |

### 11.5 What waits until scaling

Distributed locks, an outbox for event publishing, cross-instance WebSocket fan-out, read replicas, table partitioning and a circuit-breaker library are **not** needed for the MVP. They are listed so their absence is deliberate.

### 11.6 Trading charges

**Confirmed (OQ-021):** seven separately configured components — brokerage, STT, exchange transaction charges, SEBI turnover fee, stamp duty, GST and DP charges. Each has its own buy/sell applicability, no rate is hardcoded in the trading engine, and every trade keeps its full breakdown and schedule version.

**Design (Proposed).** Charges are data: a versioned `charge_schedules` row with one `charge_rules` row per component ([DATABASE_DESIGN.md §4.5](DATABASE_DESIGN.md#45-trading-module)). A single pure domain function takes a schedule, side, exchange, gross value and context, and returns seven amounts. Order preview and order execution call the same function.

1. Select the schedule in force at the execution time.
2. Compute the components that depend on trade value or are flat. A side to which a component does not apply gives zero.
3. Compute GST on the sum of the components the schedule names as its base.
4. Apply any minimum or maximum, round each component once to whole paise ([DATABASE_DESIGN.md §2.3](DATABASE_DESIGN.md#23-rounding-rules)), then add them up.
5. Store all seven amounts and the schedule version with the trade.

DP charges can be flat per security per day on sales. The function therefore needs to know whether this is the account's first sale of that **security** in that portfolio on that trading date, on either exchange. That check runs under the account lock, so two concurrent sales cannot both be charged or both be exempt.

**Rates are illustrative until verified.** Exact rates, the GST base and rounding conventions are deferred (OQ-077) and are verified against official sources while the trading engine is implemented in Phase 7. Until then every schedule is marked `is_illustrative = true`, the API exposes that flag, and nothing may present those rates as statutory or broker rates. Introducing verified rates means adding a new schedule version. Existing trades keep the version and amounts they were executed with and are never recalculated. How charges enter cost and P&L is defined in [API_SPECIFICATION.md §5.8](API_SPECIFICATION.md#58-holdings-and-portfolio).

### 11.7 Portfolio reset and account deletion

These are separate operations ([ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md), compared in [DATABASE_DESIGN.md §4.8](DATABASE_DESIGN.md#48-portfolio-reset-and-account-deletion)).

- **Reset** archives the active portfolio and opens a new one with ₹10,00,000, under the account lock. Existing trades and ledger entries are not modified, and orders change only if they are still open and must be cancelled. The normal order, trade and ledger views show only the active portfolio, so the user sees a fresh start. Watchlists and app preferences belong to the user, not the portfolio, so they are unaffected.
- **Portfolio History (Confirmed, OQ-087).** Archived portfolios stay accessible in a separate, read-only section: their orders, trades, ledger, and final holdings and P&L. No operation can change them. Holdings still open at the reset are valued at the price recorded at that moment, so an archived result never moves with the market. They are kept until the account is deleted.
- **A repeated reset is safe.** The request names the portfolio to be reset. If that is no longer the active one, nothing happens and `409 PORTFOLIO_NOT_ACTIVE` is returned, so a retry or a second device cannot wipe a portfolio that was just started.
- **Deletion (built in M7 of Phase 3)** removes the user and all their data, archived portfolios included, at once and for good. `DELETE /me` needs a live session and the current password, and shares the limits on wrong passwords with the login. `UserDeletionService` then calls the port `UserDeletion` once; a database function checks the hash and the session again under the locks and deletes everything in one transaction ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#deleting-an-account)). Entries of the audit log stay without any identity. An unknown outcome is never repeated.
- **Later:** because trading data already belongs to a portfolio, several portfolios per user can be added without restructuring. That is not in the initial release.

## 12. External-provider resilience (applies to future real adapters)

The simulated adapters are in-process and need little of this. These rules bind any external adapter.

1. **Timeouts** on every outbound call (connect and total), configured per provider.
2. **Retries** only for idempotent reads, with exponential backoff and jitter and a bounded attempt count. Execution submissions are never blindly retried; they use provider idempotency keys where available. A submission that times out has an unknown outcome, so it must not automatically become `EXECUTION_PROVIDER_ERROR`. The `paper` provider performs no I/O and cannot time out.
3. **Rate limits:** a client-side token bucket per provider sized from the provider's published limits. `429` and `Retry-After` responses are honoured.
4. **Freshness and stale data:** the hub marks a quote `STALE` when `now − as_of` exceeds the threshold during an open session (Proposed 5 s for simulated real-time). The simulator re-confirms every listing on every step, so a stale simulated quote means the engine has stalled, not that a listing is quiet. Stale quotes are shown with a flag and **block order placement** (`QUOTE_STALE`). If the live provider is down, the hub emits `ProviderStatus` events and the WebSocket sends a `status` message.
5. **Caching:** the instrument master is persisted; completed candles are cached; quotes are never served from cache past the staleness threshold without a `STALE` flag.
6. **Error normalisation:** adapters map vendor errors to `ProviderError { kind: Timeout | RateLimited | Unavailable | NotFound | Unauthorized | InvalidResponse | Unsupported, provider, retryable }`. Vendor messages are logged server-side (redacted) and never sent to clients.
7. **Circuit breaking:** deferred; a simple consecutive-failure cooldown inside an adapter is acceptable if needed.

## 13. Error handling

| Layer | Error type | Example |
|---|---|---|
| Domain | `DomainError` (typed enum) | `Overflow`, `InvalidQuantity`, `IllegalStateTransition`. Too little cash is not an error but a `FundsCheck` result, which becomes a rejection code. |
| Application | One typed error for each service, such as `RegistrationError`. It says what the caller can do, not which component failed. | `EmailTaken`, `Unavailable`, `OutcomeUnknown` |
| Infrastructure | `RepositoryError`, `ProviderError` | Unique violation, connection lost, vendor timeout |
| Interface | HTTP problem details ([API_SPECIFICATION.md §3.5](API_SPECIFICATION.md)) / WS `error` frame; order business rejections are `201` with a `rejection_code` | `422 IDEMPOTENCY_KEY_REUSED` |

Rules: map errors once at the interface boundary; use stable machine-readable `code` values; log at the boundary with the request ID; never leak SQL, stack traces or vendor payloads; `500 INTERNAL_ERROR` carries the standard problem fields and the request ID, but no `detail`.

**At the HTTP boundary** (since M6), a request passes these layers in the `api` crate, from the outside to the inside:

1. **Request ID:** accepts or makes the ID and returns it with every response.
2. **Log:** one line per request with `request_id`, `request_id_source` (`client` or `server`), `method`, `route`, `status`, `duration_ms` and, for an error, `code`. `5xx` is logged as `error`, a request for `/health` or `/ready` as `debug`, everything else as `info`. A client that leaves early is logged as `request aborted`.
3. **Problem details:** writes the body of every error, including those of Axum. A response with an error status keeps its own body only if it is marked as documented, like the `503` of `/ready`.
4. **Panics:** become `500 INTERNAL_ERROR`. The log shows where the panic happened, but not its message.
5. **Router**, with the answers for unknown paths and methods.

Logs never contain a path, query, header, body, client address or rejected request ID (NFR-OBS-01). `route` is the template, such as `/api/v1/orders/{id}`, or `unmatched`. An accepted client ID is logged, so clients must not put personal data in it.

A request body is read only through `JsonBody`, which applies the limits of [API_SPECIFICATION.md §3.5](API_SPECIFICATION.md#35-errors). Registration is the first to use it.

**The caller** (since M4 of Phase 3): the server passes the address of the TCP connection on. The extractor `Admitted` counts a request against the limit of that address before the body is read, and `Authenticated` accepts exactly one bearer token and counts the request against the limit of its user. A handler that needs a user cannot be written without `Authenticated`.

`check:ownership` also fails if the `api` crate names a port, `ApprovedProviders` or the access to a transaction (§7.2).

## 14. Security

- TLS everywhere outside local development. The database can only be reached on `127.0.0.1`, unencrypted, until TLS and hosting are designed ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#connection)). HSTS is set at the reverse proxy.
- Argon2id with 19 MiB, 2 passes and 1 lane, at most 4 at once and 16 waiting ([ADR-0010](adr/0010-security-policy.md#passwords)). Unknown-email and wrong-password failures return the same error after the same limits, delay and hash work. Equal timing is not claimed.
- Email codes follow the limits in §9.2. Password-reset requests give the same answer whether or not the email is registered, and one network cannot use up the daily allowance of a user (OQ-109 for what remains).
- Rate limits and login delays in the memory of the process, for **one instance only** ([ADR-0010](adr/0010-security-policy.md#rate-limits-and-failed-logins)). They use the address of the TCP connection and trust no proxy (M4-3). Hosting behind one needs a decision first (OQ-106).
- Registration reveals whether an email address is registered (M4-1). This must be reviewed before a public release (OQ-107).
- Failed logins never lock an account, and known leaked passwords are not blocked. Both differ from NIST SP 800-63B-4 and must be reviewed before a public release (OQ-105).
- Input validation at the interface layer; parameterised SQL only (SQLx).
- The application's database role cannot change the schema or alter ledger entries, and deletes no row itself: it may only call one function that deletes a user and four that remove old records (M7-7). Migrations use another role (Confirmed, P3-D6, [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#functions)).
- CORS is not needed for the mobile app. If a web client is added later, use an explicit allow-list.
- Secrets come from the environment or a secret store; nothing secret is committed; the mobile bundle contains no secrets (the app's only configuration is the backend base URL).
- Dependency auditing in CI (`cargo audit` / `cargo deny`; `npm audit`).
- Audit log for security-relevant events (registration, email verification, password reset, session revocation, token-reuse detection, portfolio reset, account deletion). Failed logins are not among them: storing them would let anyone fill the table (M5-10). After a deletion, the entries of the user stay without user, session and request ID (M7-6).
- Limits of emails and wrong codes hold for a user, not for an address. This must be solved before a real email service is enabled (OQ-112).
- Paper/real separation: `account_kind = 'PAPER'` is enforced by a database `CHECK` constraint in the MVP, so a real-money account cannot be created by accident.

## 15. Optional infrastructure: when it is justified

| Technology | Introduce when | Until then |
|---|---|---|
| Redis | More than one backend instance (WebSocket fan-out, shared rate limits), or a measured need for a shared quote cache. | In-process hub, cache and rate limiter. |
| TimescaleDB | Persisted candle or tick volume makes plain Postgres indexes or partitioning insufficient (measured). | Plain `candles` table with a composite primary key ([DATABASE_DESIGN.md §4.6](DATABASE_DESIGN.md#46-market-data-module)). |
| Message broker | Multiple services or an outbox for external consumers. | Not needed (modular monolith). |

Each introduction requires an ADR.

## 16. Repository layout (Confirmed, OQ-060)

Created in Phase 1. Folders marked with a later phase do not exist yet.

```text
Bullion/
├── package.json                 # npm Workspaces root (mobile, contracts)
├── LICENSE                      # MIT
├── CONTRIBUTING.md              # branch and commit conventions
├── backend/                     # Rust workspace
│   ├── Cargo.toml               # workspace manifest: declares the six crates below
│   ├── crates/
│   │   ├── domain/              # pure domain model and rules
│   │   ├── application/         # use cases + port traits
│   │   ├── simulator/           # deterministic simulation engine (no I/O)
│   │   ├── infrastructure/      # Postgres, simulator adapters, paper, virtual, local, security
│   │   ├── api/                 # Axum HTTP + WebSocket interface, OpenAPI; examples/openapi.rs prints the document
│   │   └── server/              # binaries: server (config, composition root, startup jobs) and migrate
│   ├── scripts/                 # check-crate-deps.mjs: enforces the table below and keeps the fakes out of the server; check-ownership.mjs: enforces ADR-0008; dev.mjs: runs the programs with .env; auth-keys.mjs: adds the local keys to .env; blocklist.mjs: makes the password blocklist; check-release.mjs: proves that the release programs cannot write emails to files
│   ├── .sqlx/                   # generated: what PostgreSQL says about each query
│   └── migrations/              # SQLx migrations
├── mobile/                      # Expo app, an npm workspace (app/ routes; src/ features, api client, ui)
├── contracts/                   # npm workspace: openapi.json and its TypeScript types (Phase 2), WS message schema and shared WS test messages (Phase 6)
├── docker/                      # compose file for local PostgreSQL; postgres/: its roles; backend image (Phase 10)
├── .github/workflows/           # GitHub Actions
└── docs/
```

**The workspace manifest.** `backend/Cargo.toml` is the Rust workspace manifest. It declares and coordinates the six crates in `backend/crates/`: `domain`, `application`, `simulator`, `infrastructure`, `api` and `server`. It lets them be built, checked and tested together, with one shared `Cargo.lock`. It is not a crate itself and contains no application code. Each crate also has its own `Cargo.toml`, which names the crates it depends on.

**The six crates and their dependencies.** Cargo rejects circular dependencies, and a CI check, `backend/scripts/check-crate-deps.mjs`, rejects any edge not listed here. It reads the real dependency graph from `cargo metadata`, including dev- and build-dependencies, and also fails if a seventh crate appears or if a database or HTTP library becomes reachable from an inner crate, or a database library from `api`. `cargo deny` is used only for advisories, licences and sources of third-party crates.

| Crate | Role | May depend on (Bullion crates) | Must not depend on |
|---|---|---|---|
| `domain` | Entities, value objects, business rules | None | Infrastructure, databases, HTTP frameworks, external providers, Tokio |
| `application` | Use cases, port traits, the data-mode policy | `domain` | SQLx, Axum, any adapter |
| `simulator` | Deterministic simulation engine | `domain` | Databases, network, HTTP |
| `infrastructure` | Adapters that implement the ports, including those that wrap the simulator | `application`, `domain`, `simulator` | `api`, `server` |
| `api` | Axum HTTP and WebSocket interface, message types | `application`, `domain` | `infrastructure`, `simulator`, `server`, databases |
| `server` | **Composition root:** reads configuration, builds adapters, injects them into services, starts the process | All of the above | — |

Ports are defined in `application`. Only `server` names concrete adapters. A seventh crate needs a stated reason and the owner's approval; a new vendor adapter is a module inside `infrastructure`, not a crate.

**Modules within the monolith** ([ADR-0004](adr/0004-modular-monolith.md)): `identity`, `reference_data` (instruments), `market_data` (hub, history, indices), `trading` (orders, execution), `accounts` (ledger, holdings, portfolio), `watchlists`, `simulation`. Each module owns its tables and exposes services; modules call each other only through application services, never through each other's repositories.

**Mobile structure (Proposed):** Expo Router route groups `(auth)` and `(app)/(tabs)` with tabs Markets, Watchlist, Portfolio and Orders, plus `instrument/[id]`. A thin typed API client uses the types generated from `contracts/openapi.json`. A single WebSocket manager handles reference-counted subscriptions shared across screens. Libraries for server-state caching and charts are selected in Phase 8 (OQ-050, OQ-051).

## 17. Testing strategy

| Level | Scope | Tooling |
|---|---|---|
| Domain unit | Money arithmetic, WAC, gross/net/day P&L (including the worked example in API_SPECIFICATION §5.8), charges, state machine | `cargo test`; property-based tests with `proptest`: money and orders since Phase 2, ledger and WAC invariants from Phase 7 |
| Application | Services with in-memory fake adapters, fixed `Clock`, seeded IDs | `cargo test` |
| **Adapter contract tests** | A shared suite per provider port that every adapter must pass (canonical types, ordering, provenance present, error mapping, capability honesty). This is the executable form of provider independence. | `application::test_support::contracts`, compiled only with the feature `test-support`. One macro per suite makes a test of every case, which fails if it does not finish in time. The in-memory fakes pass them; each real adapter must too. |
| Ownership (Confirmed, OQ-095) | `OrderService` cannot write trades, `SettlementService` cannot commit, `OrderService` cannot reach account management, account operations cannot reach trades, nothing is usable after commit; the deletion reaches neither sessions nor accounts, and login and clean-up cannot delete a user | A script that inserts each forbidden call into a copy of the `application` crate and expects a specific compiler error at that line: `backend/scripts/check-ownership.mjs` |
| **Persistence contract tests** | Transactions, the account lock, idempotency and the refusals of the repositories. The account part and the trading part are separate suites, for Phases 3 and 7. The fakes prove nothing about PostgreSQL ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#what-the-tests-prove)). | The same module, run against the fakes and, for accounts, against real Postgres since M2 of Phase 3 |
| Persistence integration | Repositories, constraints, migrations against real Postgres | `sqlx::test`, which gives every test its own database. Marked `ignore`, because they need PostgreSQL; `npm run db:test` runs them ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#tests)). |
| Programs with a database | Start, refusals, migration command, losing and finding the database | The real programs as processes, in the same way |
| Concurrency | N parallel buys on one account never overdraw; N parallel requests with one key yield one order and N identical responses; rollback of the first attempt lets the duplicate proceed | Integration tests with real Postgres |
| Simulator | Determinism (same seed → identical output, golden files), continuity at the history/live boundary, tick-size and band constraints | `cargo test` |
| API | HTTP status and error codes, auth, pagination; OpenAPI spec drift check | Axum test harness |
| **WebSocket contract** (Confirmed, OQ-062) | Message structure, required fields and types, valid and invalid messages, price updates, several instruments, disconnection, reconnection ([API_SPECIFICATION.md §7.7](API_SPECIFICATION.md#77-contract-tests)); slow-consumer eviction | The same shared messages, checked by Rust and TypeScript tests |
| Authentication | Rotation, reuse detection, revocation, several sessions per user, algorithm restriction, trading blocked until the email is verified | Integration tests with real Postgres |
| Reset and deletion | Reset keeps watchlists and old rows and is safe to repeat; deletion leaves no row of the user, and the test fails for a table that it does not know | Integration tests with real Postgres |
| Mobile | Components and hooks; formatting (₹, IST, Indian digit grouping) | Jest + React Native Testing Library |
| End-to-end | Register → verify email → buy → sell → P&L on an Android emulator, plus manual checks on a real device | Deferred to Phase 9 (Maestro or Detox candidate) |

**SQLx compile-time checking and CI.** `query!`/`query_as!` macros check SQL against a database at compile time. Strategy (Confirmed 2026-12-27, M1-9 and M1-10; built in M1 of Phase 3):
1. Commit the `.sqlx/` offline metadata produced by `npm run db:prepare`. It migrates a scratch database first, because new queries do not compile before their metadata exists.
2. Normal builds and IDE checks use `SQLX_OFFLINE=true` (`backend/.cargo/config.toml`), so no database is needed.
3. CI starts PostgreSQL with the same Compose file, role script and commands as a developer. It checks the metadata (`npm run db:prepare -- --check`), which also fails for files of queries that no longer exist, migrates, runs the tests that need PostgreSQL, and lets the release server lose and find its database.

**CI (Confirmed: GitHub Actions).** The first workflow, `.github/workflows/ci.yml`, was added in Phase 1. It covers Rust and mobile formatting, linting, tests and builds, the crate dependency rules, dependency audits, secret scanning, and since M1 of Phase 3 everything that needs PostgreSQL. Since M7 of Phase 2 it also regenerates the API contracts and fails if the committed files differ ([API_SPECIFICATION.md §2.1](API_SPECIFICATION.md#21-rules-of-the-rest-contract-confirmed-2026-12-26-oq-097)). The Android check bundles the app's JavaScript; it does not build an APK. Still to come, each with the code it checks: drift checks for the WebSocket contract, and builds of the backend image and the APK.

## 18. Environments and distribution

| Stage | Approach | Status |
|---|---|---|
| Local development | The developer's computer. PostgreSQL runs in Docker; the backend and Expo tooling run directly on the machine. | Confirmed |
| Hosted | The Rust backend and PostgreSQL run in the cloud, and must do so **before** the app is given to anyone else. | Confirmed; provider deferred (OQ-083) |
| Android distribution | Direct APK download, for example from GitHub Releases. Google Play is outside the initial scope. | Confirmed; signing details deferred (OQ-084) |

### 18.1 Installing and updating the APK

Final instructions are written in Phase 10. They must cover at least this:

**Installing:** download the APK from the project's release page only; compare its published checksum; allow the browser or file manager to install unknown apps when Android asks; install; withdraw that permission afterwards if not needed.

**Updating:** download and install the newer APK over the existing one. Android accepts this only if both are signed with the **same key** and the version code is not lower. There is no automatic update, so the app compares its version with the minimum published in `meta/capabilities` and tells the user when an update is needed (Proposed).

**The signing key is critical.** If it is lost, existing users cannot update and must uninstall first. Account data survives, because it lives on the backend. The key must be backed up, and kept out of the repository.

**Android developer verification.** Google [states](https://support.google.com/android-developer-console/answer/16561738?hl=en) that certified Android devices will check that apps, including those installed outside Google Play, come from a verified developer. This began in some countries in September 2026 and is due to expand globally in 2027. Google also describes a free limited account for hobbyists (up to 50 devices), a full account with a fee, an extra confirmation flow for advanced users, and installation by ADB. Which route Bullion uses is part of OQ-084 and must be settled before release, or some users may be unable to install the APK.

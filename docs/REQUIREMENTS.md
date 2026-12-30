# Bullion — Requirements

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23 |
| **Last updated** | 2026-12-27 |
| **Related** | [PROJECT_BRIEF](PROJECT_BRIEF.md) · [ARCHITECTURE](ARCHITECTURE.md) · [API_SPECIFICATION](API_SPECIFICATION.md) · [MARKET_SIMULATION](MARKET_SIMULATION.md) · [OPEN_QUESTIONS](OPEN_QUESTIONS.md) |

## 1. Conventions

- Requirement IDs: `FR-<AREA>-NN` (functional), `NFR-<AREA>-NN` (non-functional).
- **Scope**: `MVP` or `Future`.
- **Status**: `Confirmed` (owner-approved), `Proposed` (default awaiting confirmation — see the referenced `OQ-` item), `Requires decision`.
- Keywords **must / should / may** follow RFC 2119 meaning.
- Terminology follows the [glossary in ARCHITECTURE.md §2](ARCHITECTURE.md#2-glossary). In particular, a **company** is the underlying business, a **security** is one share class identified by its ISIN, and an **instrument** is one exchange listing of a security (or an index). Users trade instruments and hold securities. A **trade** is a fill of a user's paper order; market activity is described with **tick** and **last traded price (LTP)**.

## 2. Authentication and user accounts (AUTH)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-AUTH-01 | Users must be able to register with email and password. | MVP | Confirmed (OQ-010) |
| FR-AUTH-02 | Passwords must be hashed with Argon2id; plaintext passwords must never be stored or logged. | MVP | Confirmed (OQ-010) |
| FR-AUTH-03 | Login must issue a JWT access token valid for 15 minutes, signed with Ed25519, and a refresh token. The refresh session is sliding: it lasts 30 days and is extended on every successful refresh. The private signing key stays on the backend and is never in the mobile app. | MVP | Confirmed (OQ-011) |
| FR-AUTH-04 | Refresh tokens must be rotated on every use; reuse of a rotated token must be detected and revoke the session. A client must send one refresh at a time, and must never send a token again after an unknown outcome. | MVP | Confirmed (OQ-011, M5-1, M5-2) |
| FR-AUTH-05 | Logging out must revoke the current session. Users must also be able to see their sessions, page by page, and to revoke any single device. | MVP | Confirmed (OQ-011, M5-9) |
| FR-AUTH-06 | Email addresses must be unique case-insensitively. | MVP | Confirmed (M3-10) |
| FR-AUTH-07 | Login and registration must be rate-limited per IP. Failed logins are also limited per email and IP together, and delayed per email, but never lock an account. | MVP | Confirmed (OQ-100) |
| FR-AUTH-08 | Users must be able to delete their account. This permanently deletes portfolios, orders, trades, holdings, the cash ledger and associated data, except records that a legal or security obligation independently requires. No blanket retention period is assumed ([COMPLIANCE_AND_DATA.md §8.4](COMPLIANCE_AND_DATA.md#84-account-deletion)). | MVP | Confirmed (OQ-041); applicable obligations need legal review |
| FR-AUTH-09 | Registration must create one virtual account with one active portfolio credited with ₹10,00,000, together with the user, the default watchlist and the first session, in one transaction. | MVP | Confirmed (OQ-016, P3-D4) |
| FR-AUTH-10 | Users must verify their email address with a six-digit code before they can place paper trades. | MVP | Confirmed (OQ-012, OQ-086); email service deferred (OQ-085) |
| FR-AUTH-15 | Email codes must expire, be single-use, and have a resend cooldown and an attempt limit. They must be stored only as keyed hashes and never logged. | MVP | Confirmed (OQ-086, OQ-100) |
| FR-AUTH-12 | Users must be able to reset a forgotten password through their registered email. A reset signs out every device. | MVP | Confirmed (OQ-012, P3-D11) |
| FR-AUTH-13 | Tokens must be kept in Android's secure storage. | MVP | Confirmed (OQ-011) |
| FR-AUTH-14 | Users must be able to use the same account on several Android devices, with the same portfolio, orders and watchlists on each. All account data lives on the backend, so no data depends on one phone. | MVP | Confirmed |
| FR-AUTH-16 | Registration must require an explicit declaration that the user is 18 or older. No date of birth is collected. | MVP | Confirmed (OQ-044). ⚖ Legal review is mandatory before a public release. |
| FR-AUTH-17 | Registration must record which version of the notice was accepted, and when. | MVP | Confirmed (P3-D10). The present one is a [draft](PRIVACY_NOTICE_DRAFT.md) and not suitable for a public release. |
| FR-AUTH-11 | Phone OTP login. | Future | Proposed: not required initially |

Authentication (identity) is separate from the virtual account (money and holdings). See [ARCHITECTURE.md §9](ARCHITECTURE.md#9-authentication-boundaries).

## 3. Instruments (INST)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-INST-01 | The system must hold an instrument master of 50 real Indian companies from different sectors, with verified names, symbols, ISINs and listing identifiers. | MVP | Confirmed (OQ-002); exact list deferred (OQ-082) |
| FR-INST-02 | A company may have several securities, each identified by its ISIN. A security may be listed on NSE, BSE or both. Each listing is a distinct instrument with its own internal UUID and exchange-specific identifiers. | MVP | Confirmed (OQ-015) |
| FR-INST-03 | Instrument types: `EQUITY` (tradable) and `INDEX` (display only, not tradable). | MVP | Proposed (OQ-003, OQ-004) |
| FR-INST-04 | Users must be able to search instruments by symbol, company name and ISIN, filtered by exchange and type. | MVP | Confirmed (search) |
| FR-INST-05 | An instrument detail view must show company name, exchange, symbol, ISIN, sector, tick size, lot size, tradability status, latest quote and data provenance. | MVP | Confirmed |
| FR-INST-06 | A company view must list the company's securities and each security's listings. | MVP | Proposed |
| FR-INST-07 | Provider-specific identifiers must be stored in a separate mapping structure, never as the primary identity. | MVP | Confirmed |
| FR-INST-08 | Initial reference data comes from official NSE and BSE reference files, subject to their access and usage terms. The source must be recorded. | MVP | Confirmed (OQ-030); terms to be reviewed in Phase 4 |
| FR-INST-09 | The exact 50 companies and their verified reference-data import. | MVP | Deferred to Phase 4 (OQ-082) |
| FR-INST-11 | Every security with an active listing must have one primary listing: NSE if listed there, otherwise BSE. | MVP | Confirmed (OQ-081) |
| FR-INST-10 | ETFs, F&O, SME-segment listings. | Future | Proposed: excluded from MVP |

## 4. Market overview (MKT)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-MKT-01 | Show market status (open/closed/pre-open, demo-mode indicator) per exchange. | MVP | Proposed |
| FR-MKT-07 | Follow the official NSE and BSE trading holiday calendars, separately for each exchange. Simulated prices must not change on market holidays. | MVP | Confirmed (OQ-072) |
| FR-MKT-02 | Show two original simulated indices: **Bullion 50** (50 companies) and **Bullion 30** (30 companies). | MVP | Confirmed (OQ-005); constituents and calculation deferred (OQ-090) |
| FR-MKT-06 | Simulated indices must include BSE-only constituents, must not jump when a price is stale or missing, and must not use official index names or suggest affiliation with NSE, BSE or an index provider. | MVP | Confirmed (OQ-005) / Proposed (method) |
| FR-MKT-03 | Show top gainers, top losers and most active (by volume) instruments within the universe. | MVP | Proposed |
| FR-MKT-04 | Every overview figure must carry provenance and be visibly labelled as simulated. | MVP | Confirmed |
| FR-MKT-05 | Sector heatmap, 52-week high/low lists. | Future | Proposed |

## 5. Quotes and market depth (QUOTE)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-QUOTE-01 | Clients must receive streaming quote updates over WebSocket: LTP, change, % change, OHLC for the session, previous close, volume, best bid/ask with quantities, timestamp and provenance. | MVP | Confirmed (simulated live quotes) |
| FR-QUOTE-02 | Clients must be able to fetch a quote snapshot over REST. | MVP | Proposed |
| FR-QUOTE-03 | Clients must be able to subscribe to five-level simulated market depth per instrument. | MVP | Confirmed (depth) / Proposed (five levels, OQ-023) |
| FR-QUOTE-04 | Quotes older than the configured staleness threshold must be marked `STALE` and visibly flagged in the UI. | MVP | Proposed |
| FR-QUOTE-05 | Outside market hours, the last session's closing quote must be shown, with market status `CLOSED`. | MVP | Proposed |
| FR-QUOTE-06 | Real live or delayed quotes from a licensed provider. | Future | Requires licensing (OQ-031) |

## 6. Charts (CHART)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-CHART-01 | Clients must be able to fetch historical OHLCV candles for an instrument by interval and time range. | MVP | Confirmed |
| FR-CHART-02 | Supported intervals: `1m`, `5m`, `15m`, `1h`, `1d`. | MVP | Proposed (OQ-024) |
| FR-CHART-03 | The latest candle must update live from the quote stream; there must be no discontinuity between historical candles and live prices. | MVP | Confirmed |
| FR-CHART-08 | Every candle must identify its source. Candles cover regular trading sessions; in demo mode, all 24 hours. | MVP | Confirmed (requirement) / Proposed (demo mode, OQ-073) |
| FR-CHART-04 | History depth: 2 years of daily candles and 30 trading days of 1-minute candles. API limits must not promise more than the history that exists. | MVP | Proposed (OQ-024) |
| FR-CHART-05 | Chart type: candlestick and line. | MVP | Proposed |
| FR-CHART-06 | Technical indicators and drawing tools. | Future | Proposed |
| FR-CHART-07 | The chart library must be selected during frontend implementation after an Expo-compatibility evaluation. | MVP | Deferred (OQ-050) |

## 7. Watchlists (WL)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-WL-01 | Users must be able to create, rename, reorder and delete watchlists. Deleting one deletes no security and no holding. The default watchlist can be renamed. It can be deleted if another watchlist exists; the first remaining one in the saved display order then becomes the default automatically, without a selection dialog. The last remaining watchlist cannot be deleted. | MVP | Confirmed (OQ-019, OQ-099, OQ-103) / Proposed (reordering) |
| FR-WL-02 | Users must be able to add, remove and reorder entries in a watchlist. An entry is a listing that the user selects, on NSE or BSE, and belongs to its security (ISIN). A watchlist must not contain the same security twice, not even through different listings. Different watchlists may contain the same security. | MVP | Confirmed (OQ-019, OQ-099) / Proposed (reordering) |
| FR-WL-03 | Limits: 10 watchlists per user, 50 securities per watchlist. | MVP | Confirmed (OQ-019) |
| FR-WL-04 | A new user receives one empty watchlist named `Watchlist`, which is their default. | MVP | Confirmed (OQ-019) |
| FR-WL-05 | Watchlist rows show live quotes via WebSocket subscription. | MVP | Confirmed |
| FR-WL-06 | A user has exactly one default watchlist and must be able to make any of their existing watchlists the default. | MVP | Confirmed (OQ-103) |

## 8. Paper orders (ORD)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-ORD-01 | Users must be able to place **market** buy and sell orders for tradable equity instruments. | MVP | Confirmed |
| FR-ORD-02 | Quantity must be a positive whole number and a multiple of the instrument's lot size (1 for cash equities). | MVP | Proposed |
| FR-ORD-03 | Buys must be rejected if available cash is insufficient for estimated value plus estimated charges. | MVP | Confirmed (no overdraw) |
| FR-ORD-04 | Sells must be rejected if the held quantity of the security, across all exchanges, is insufficient (no short selling). | MVP | Proposed (OQ-014) |
| FR-ORD-05 | Orders must be rejected when the market is closed, including on exchange holidays. Demo mode, off by default, is the only exception. | MVP | Confirmed (OQ-072) / Proposed (demo mode, OQ-073) |
| FR-ORD-06 | Orders must be rejected if the reference quote is stale or unavailable. | MVP | Proposed |
| FR-ORD-07 | Market orders execute instantly in simulation. Buys fill at the best ask, sells at the best bid, for the full quantity. | MVP | Confirmed (instant execution) / Proposed (fill price, OQ-022) |
| FR-ORD-08 | Order submission must be idempotent via a client-supplied idempotency key, including when identical requests arrive at the same time. | MVP | Confirmed (engineering concern) |
| FR-ORD-09 | Every order must follow the documented lifecycle ([ARCHITECTURE.md §11.3](ARCHITECTURE.md#113-order-lifecycle)); every transition must be recorded. | MVP | Confirmed |
| FR-ORD-10 | Users must be able to preview estimated value and charges before submitting. | MVP | Proposed |
| FR-ORD-11 | Users must be able to list orders (filter by status, instrument, date) and view order detail. | MVP | Confirmed |
| FR-ORD-12 | Limit and stop-loss orders, order modification and cancellation, partial fills, order-book walking. | Future | Confirmed as possible future |
| FR-ORD-13 | Users must be able to choose the exchange when ordering a security listed on both, and to buy through one listing and sell through another listing of the same ISIN. The order and trade must keep the actual exchange. | MVP | Confirmed (OQ-015) |
| FR-ORD-14 | Placing an order must require a verified email address (FR-AUTH-10). | MVP | Confirmed (OQ-012) |

### 8.1 Trading charges (CHG)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-CHG-01 | Simulate seven separate charges: brokerage, STT, exchange transaction charges, SEBI turnover fee, stamp duty, GST and DP charges. | MVP | Confirmed (OQ-021) |
| FR-CHG-02 | Each charge must be configurable on its own, including whether it applies to buys, sells or both. Rates and rules must not be hardcoded in the trading engine. | MVP | Confirmed (OQ-021) |
| FR-CHG-03 | Every trade must keep its full charge breakdown and the charge-schedule version used. A later schedule must not change past trades. | MVP | Confirmed (OQ-021) |
| FR-CHG-04 | Users must see gross transaction value, each charge and the net cash impact, in the order preview and in trade history. | MVP | Confirmed (OQ-021) |
| FR-CHG-05 | Charge rates are illustrative, and marked so, until verified against official sources while the trading engine is implemented. Illustrative rates must never be presented as actual rates. | MVP | Confirmed (OQ-021); exact rates deferred (OQ-077) |

## 9. Virtual accounts (ACCT)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-ACCT-01 | Each portfolio starts with ₹10,00,000 credited through a ledger entry. | MVP | Confirmed |
| FR-ACCT-02 | Cash movements must be recorded in an append-only cash ledger; the cash balance must always equal the sum of the portfolio's ledger entries. | MVP | Confirmed (ledger integrity) |
| FR-ACCT-03 | Cash balance must never become negative. | MVP | Confirmed |
| FR-ACCT-04 | Settlement is immediate: sale proceeds are available at once; purchased shares are sellable at once. | MVP | Proposed (OQ-017) |
| FR-ACCT-05 | Users can view cash balance, invested value, current value and the ledger. | MVP | Proposed |
| FR-ACCT-06 | Users must be able to reset their portfolio completely: balance back to ₹10,00,000, holdings cleared, open orders cancelled, earlier orders and trades removed from the normal views, P&L statistics back to zero. Watchlists and app preferences are kept. | MVP | Confirmed (OQ-018) |
| FR-ACCT-09 | Portfolios archived by a reset must be accessible in a read-only Portfolio History section. | MVP | Confirmed (OQ-087) |
| FR-ACCT-07 | Several virtual portfolios per user. The data model must allow this later without restructuring. | Future | Confirmed (design constraint, OQ-018); feature not in MVP |
| FR-ACCT-08 | Virtual accounts are always of kind `PAPER`; no code path may treat them as real-money accounts. | MVP | Confirmed |

## 10. Holdings and portfolio performance (PORT)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-PORT-08 | Holdings are per security (ISIN). NSE and BSE purchases of the same ISIN share one holding; different ISINs are always separate holdings, even for the same company. | MVP | Confirmed (OQ-015) |
| FR-PORT-01 | Holdings show quantity, average cost, invested value, current value, unrealised P&L (absolute and %), and day P&L. | MVP | Confirmed |
| FR-PORT-02 | Average cost uses the weighted-average-cost method and excludes charges. The total cost is stored, not a rounded average. | MVP | Confirmed (OQ-013, OQ-078) |
| FR-PORT-03 | Realised P&L is recorded per sell trade and accumulated per holding and per portfolio. | MVP | Confirmed |
| FR-PORT-04 | P&L is shown gross and net of charges. Purchase charges are tracked separately and allocated to realised P&L as shares are sold; selling charges are included in net realised P&L. Nothing is counted twice. | MVP | Confirmed (OQ-021, OQ-078) |
| FR-PORT-09 | P&L and day P&L follow the formulas and worked example in [API_SPECIFICATION.md §5.8](API_SPECIFICATION.md#58-holdings-and-portfolio), covered by automated tests. | MVP | Confirmed (cost and P&L method, tests) / Proposed (day P&L formula) |
| FR-PORT-05 | Holdings are valued at the latest quote of the security's primary listing. | MVP | Confirmed (OQ-081) |
| FR-PORT-06 | Portfolio summary: total invested, current value, unrealised, realised and day P&L (each gross and net), total charges, cash, total account value. | MVP | Proposed |
| FR-PORT-07 | Portfolio value history chart. | Future | Proposed |

## 11. Transaction history (HIST)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-HIST-01 | Users can list their trades with exchange, price, quantity, gross value, charges breakdown, net cash impact, the reference quote used, timestamp and provenance. | MVP | Confirmed |
| FR-HIST-02 | Users can list cash-ledger entries. | MVP | Proposed |
| FR-HIST-03 | Lists are cursor-paginated, newest first. | MVP | Proposed |
| FR-HIST-04 | Export (CSV) of trades. | Future | Proposed |

## 12. Data provenance (PROV)

| ID | Requirement | Scope | Status |
|---|---|---|---|
| FR-PROV-01 | Every market-data payload (quote, depth, candle, index value) must include provenance: source type, provider, simulated flag, timestamp, freshness. | MVP | Confirmed |
| FR-PROV-02 | Every trade must record the quote it was priced from and the execution provider. | MVP | Confirmed |
| FR-PROV-03 | The mobile UI must persistently indicate when displayed data is simulated. | MVP | Confirmed |
| FR-PROV-05 | Real and simulated market data must be strictly separated: never combined, never presented as equivalent. A central policy enforces this. Simulated is the default. | MVP | Confirmed (OQ-075) |
| FR-PROV-04 | Provider attribution must be displayed where a provider's terms require it. | Future | Confirmed (principle) |

## 13. Non-functional requirements

Targets are **Proposed** (OQ-025) and sized for a single-instance portfolio deployment, not production scale.

| ID | Requirement |
|---|---|
| NFR-PERF-01 | Simulated quote updates published at ~1 per second per listing during an open session. |
| NFR-PERF-02 | Server-side latency from quote generation to WebSocket send: p95 < 100 ms at target load. |
| NFR-PERF-03 | Order placement (REST round trip excluding network): p95 < 200 ms. |
| NFR-PERF-04 | Instrument search: p95 < 100 ms. |
| NFR-SCALE-01 | One backend instance supports 200 concurrent WebSocket connections, each with up to 100 subscriptions. |
| NFR-REL-01 | Process restart must not produce chart discontinuities or lose committed orders or ledger entries. |
| NFR-REL-02 | All money-moving operations are atomic; partial application is impossible. |
| NFR-REL-03 | Availability is best-effort (portfolio project); graceful degradation over failure — for example, stale quotes are flagged rather than hidden. |
| NFR-SEC-01 | All traffic over TLS outside local development. |
| NFR-SEC-02 | No provider credentials or secrets in the mobile app or repository. |
| NFR-SEC-03 | OWASP ASVS Level 1 controls for authentication and session management, as a guiding checklist. |
| NFR-CORR-01 | Monetary amounts are stored as whole paise. No floating-point type is used for them, and every rounding is explicit. The simulator's internal state may use floating point. (Confirmed, OQ-079, OQ-088) |
| NFR-CORR-03 | Users see all monetary values in rupees, never in paise. (Confirmed, OQ-088) |
| NFR-CORR-02 | Timestamps stored in UTC; displayed in IST (Asia/Kolkata). |
| NFR-MAINT-01 | Domain and application layers have no dependency on infrastructure crates. |
| NFR-MAINT-03 | Each market-data provider (instrument, historical, live) can be replaced independently of the others, without changing the mobile app, core domain logic or public API contracts. A central data-mode policy prevents real and simulated data from running side by side ([ARCHITECTURE.md §7.5](ARCHITECTURE.md#75-data-mode-policy)). Paper execution and virtual accounts behave identically whichever is chosen. No such guarantee is made for real brokerage. |
| NFR-TEST-01 | The WebSocket message contract is a JSON Schema generated from the Rust message types, covered by automated contract tests ([API_SPECIFICATION.md §7.7](API_SPECIFICATION.md#77-contract-tests)), with manual Android testing in addition. (Confirmed, OQ-062, OQ-089) |
| NFR-DEP-01 | The backend and PostgreSQL run in the cloud before the app is distributed externally. (Confirmed, OQ-040) |
| NFR-DEP-02 | The Android app is distributed as a direct APK download, with documented installation and update steps. (Confirmed, OQ-043) |
| NFR-MAINT-02 | Each provider port has a shared contract-test suite that every adapter must pass. |
| NFR-OBS-01 | Structured logs with request IDs; no personal data or tokens in logs. |
| NFR-OBS-02 | Health (`/health`) and readiness (`/ready`) endpoints. |
| NFR-UX-01 | Android 10+ support (Proposed, OQ-052); the app must remain usable on mid-range devices while streaming 50 quotes. |
| NFR-A11Y-01 | Gains and losses must not be conveyed by colour alone (use signs and arrows as well). |

## 14. Future features (not in MVP)

Limit/stop-loss/GTT orders; partial fills and book walking; order cancellation and modification; intraday products and short selling; T+1 settlement; corporate actions; multiple portfolios; price alerts and push notifications; news; portfolio analytics and value history; licensed real historical/live data; external instrument master; iOS release; Google Play release.

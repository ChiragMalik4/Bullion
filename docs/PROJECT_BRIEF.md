# Bullion — Project Brief

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23 |
| **Last updated** | 2026-12-27 |
| **Related** | [REQUIREMENTS](REQUIREMENTS.md) · [ARCHITECTURE](ARCHITECTURE.md) · [OPEN_QUESTIONS](OPEN_QUESTIONS.md) · [COMPLIANCE_AND_DATA](COMPLIANCE_AND_DATA.md) |

Statements in this document are labelled **Confirmed** (approved by the project owner) or **Proposed** (a default awaiting confirmation; tracked in [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md)). Unlabelled scope statements in §5 follow the labels given there.

---

## 1. Vision

Bullion is an Android-first mobile application for tracking the Indian equity market (NSE and BSE) and practising trading with virtual money. It reproduces the *engineering* of a professional Indian trading application — instrument master, market-data pipeline, streaming quotes, market depth, order lifecycle, ledger-backed accounts and portfolio accounting — while executing every trade against a simulated paper-trading engine.

The defining engineering goal is **market-data provider independence**: instrument, historical and live-data sources each sit behind a port, so the planned simulated sources can later be replaced with licensed providers, without rewriting the mobile app, the domain logic, portfolio calculations or the public API/WebSocket contracts.

Paper execution and virtual accounts also sit behind ports, but they are Bullion's own components and work the same whichever data provider is used. Real brokerage would be a separate system with its own sources of truth, not a configuration change ([ARCHITECTURE.md §7.4](ARCHITECTURE.md#74-what-can-be-replaced-and-what-cannot)).

## 2. Purpose

Bullion is a **portfolio and educational project**. It exists to demonstrate skills relevant to fintech and stock-market engineering roles:

- Hexagonal architecture applied to a real domain with genuinely swappable market-data providers.
- Correct financial arithmetic (integer paise, explicit rounding, ledgers, weighted-average cost, realised/unrealised P&L).
- Concurrency-safe, idempotent order handling with transactional integrity.
- Low-latency streaming over WebSockets with backpressure and resynchronisation.
- A coherent, reproducible market simulator.
- Data-provenance discipline and awareness of Indian market-data licensing and privacy obligations.

**Bullion is not** a stock exchange, a broker, a regulated trading platform or an investment adviser. It does not execute real-money trades, accept deposits or process withdrawals. (Confirmed)

## 3. Target users

| User | Need |
|---|---|
| Learners and retail-investing beginners | Practise placing orders and tracking a portfolio without financial risk. |
| Technical reviewers (recruiters, interviewers, engineers) | Inspect a well-documented, realistic fintech architecture and a working demo. |
| The developer (project owner) | A structured vehicle to build and showcase production-grade engineering. |

## 4. Product scope summary

### Confirmed
- Market: India; exchanges NSE and BSE.
- Platform: Android-first mobile application (iOS is not a target for the MVP).
- Instrument universe: **50 real Indian companies** from different sectors; the exact list is chosen in Phase 4. A company may have separate NSE and BSE listings, and listings are not counted as separate companies.
- Holdings are per security (ISIN): the same shares bought on NSE and BSE form one holding and can be sold on either exchange. The user chooses the exchange when ordering.
- Seven individually configurable simulated trading charges, with a full breakdown kept on every trade.
- Virtual paper trading only; ₹10,00,000 initial virtual capital. A portfolio can be reset completely and started again; earlier ones stay readable in Portfolio History.
- Initial order type: market orders with instant simulated execution. Limit and stop-loss orders are possible future features.
- Data strategy: real company names and listing information where usage is permitted; clearly identified simulated prices, history and market activity where real data is restricted, unavailable or expensive.
- Simulated and real market data are strictly separated. The initial release is simulated only.
- Simulated trading follows the official NSE and BSE holiday calendars.
- Two original simulated indices, Bullion 50 and Bullion 30, unconnected to any official index.
- Weighted-average cost excluding charges, with P&L shown gross and net. Amounts are stored in whole paise and shown in rupees.
- Email and password accounts, email verified with a six-digit code before trading, password reset, and use on several Android devices.
- Adults (18+) only, by self-declaration at registration; legal review of this is mandatory before a public release.
- Account deletion removes the user's trading data.
- Distribution as a direct APK download; Google Play is outside the initial scope.
- Features: authentication and user accounts, instrument listing/search/details, historical charts, simulated live quotes, simulated market depth, watchlists, portfolio and holdings, realised/unrealised P&L, order and trade history.

### Proposed MVP defaults (see [OPEN_QUESTIONS.md](OPEN_QUESTIONS.md))
Equities only; indices displayed but not tradable; no F&O; delivery-style holdings; no short selling; immediate virtual settlement; a demo mode for testing outside market hours, off by default; no corporate actions; paper orders do not move prices; buys fill at best ask, sells at best bid.

## 5. Key features (MVP)

1. **Accounts & authentication** — register, verify email, log in on several devices, reset password, log out, delete account.
2. **Instrument master** — 50 companies, their securities and NSE/BSE listings, search and detail pages.
3. **Market overview** — market status, the simulated Bullion 50 and Bullion 30, top gainers/losers and most active listings within the universe.
4. **Quotes & depth** — streaming simulated quotes and five-level simulated market depth.
5. **Charts** — historical candles at several intervals, continuous with the live feed.
6. **Watchlists** — named lists of listings with live prices, with at most one listing per security in a list.
7. **Paper trading** — market buy/sell orders, simulated fills, charges, explicit order lifecycle.
8. **Virtual account** — cash balance backed by an append-only cash ledger; full portfolio reset; read-only Portfolio History.
9. **Portfolio** — holdings, average cost, realised, unrealised and day P&L, gross and net of simulated charges.
10. **History** — orders, trades and cash-ledger history.

Every price, candle, depth level and execution shown in the MVP is simulated and is labelled as such in the UI and in every API/WebSocket payload ([COMPLIANCE_AND_DATA.md §2](COMPLIANCE_AND_DATA.md)).

## 6. Technology stack

| Area | Technology | Status |
|---|---|---|
| Mobile | React Native, Expo, TypeScript, Expo Router | Confirmed |
| Backend | Rust, Axum, Tokio, SQLx, Serde | Confirmed |
| Database | PostgreSQL | Confirmed |
| Streaming | WebSockets | Confirmed |
| Architecture | Hexagonal (ports and adapters), modular monolith, monorepo | Confirmed |
| Tooling | npm Workspaces, Cargo; Docker for local infrastructure; GitHub Actions for automated checks | Confirmed |
| Licence | MIT | Confirmed |
| Optional, only when justified | Redis; TimescaleDB (not required initially) | Deferred (OQ-066, OQ-067) |

Docker and GitHub Actions are used from Phase 1. Any further technology (libraries included) must be justified in the relevant document or an ADR before it is introduced.

## 7. MVP boundaries

**In the MVP:** everything in §5, running against simulated providers (`local`, `synthetic`, `simulated`, `paper`, `virtual`), with automated CI and a repeatable deployment (Docker and GitHub Actions).

**Explicitly out of the MVP:**
- Real-money trading, deposits, withdrawals, KYC, broker integration.
- Real live NSE/BSE prices (unless appropriate data rights are obtained — see [COMPLIANCE_AND_DATA.md](COMPLIANCE_AND_DATA.md)).
- F&O, currency, commodity, mutual funds, IPOs.
- Limit, stop-loss, GTT, bracket/cover orders; partial fills; order-book walking.
- Short selling, intraday/margin products, T+1 settlement simulation.
- Corporate actions (splits, bonuses, dividends).
- News, alerts, push notifications, social features, investment recommendations.
- iOS release; web client; Google Play listing.
- Several portfolios per user (the data model allows them later).

## 8. Success criteria

1. A reviewer can install the APK, register, verify their email, see clearly-labelled simulated live prices, place market orders and watch holdings and P&L update correctly.
2. Swapping any market-data provider is demonstrably an adapter, configuration and mapping change, proven by adapter contract tests ([ARCHITECTURE.md §17](ARCHITECTURE.md#17-testing-strategy)).
3. Concurrent order submission cannot overdraw a virtual account; duplicate submissions, including simultaneous ones, produce one order (proven by automated tests).
4. Charts and live quotes are continuous — no jumps at the history/live boundary or across restarts.
5. The documentation set accurately describes the built system.

## 9. Branding

Bullion has its own name, visual identity and UI. It must not copy the branding, logos, colour schemes, layouts or proprietary design of existing trading applications. Exchange and index names and trademarks are used only descriptively ([COMPLIANCE_AND_DATA.md §6](COMPLIANCE_AND_DATA.md)).

# Bullion — Open Questions and Decision Register

| | |
|---|---|
| **Status** | Living document. Phases 0, 1 and 2 approved by the owner; in Phase 3, the sequence of its milestones and the plan of M1 approved on 2026-12-27, M1 to M6 merged, and the plan of M7 approved on 2026-12-31; M7 implemented, its final verification (step 7) and the owner's approval outstanding |
| **Last updated** | 2027-01-02 |

This register is the single source of truth for decision status. Other documents reference items by ID (`OQ-NNN`). A proposed default is **not** a requirement until it is marked Confirmed here by the project owner.

## Classification

| Status | Meaning |
|---|---|
| **Confirmed** | Approved by the project owner. Change only through an explicit decision (and an ADR where architectural). |
| **Proposed** | A default the documents are written against; awaiting confirmation. May be confirmed or changed during review. |
| **Requires decision** | No adequate default; the owner must decide, typically before the phase listed. None at present. |
| **Deferred** | Intentionally postponed to a later phase. Not a blocker for Phase 0 approval. |

---

## A. Confirmed decisions (for reference)

| ID | Decision | Source |
|---|---|---|
| C-01 | Name: Bullion; a portfolio and educational project; not an exchange, broker or regulated platform. | Phase 0 brief |
| C-02 | Market India; exchanges NSE and BSE. | Phase 0 brief |
| C-03 | Android-first mobile app: React Native, Expo, TypeScript, Expo Router. | Phase 0 brief |
| C-04 | Backend: Rust, Axum, Tokio, SQLx, Serde. Database: PostgreSQL. | Phase 0 brief |
| C-05 | Hexagonal architecture; modular monolith; monorepo with npm Workspaces and Cargo. | Phase 0 brief; final decisions |
| C-06 | Five provider ports: InstrumentProvider, HistoricalDataProvider, LiveMarketDataProvider, ExecutionProvider, AccountProvider; configuration-driven DI. | Phase 0 brief |
| C-07 | Canonical models; internal UUIDs; separate provider mapping table; company, security and listing modelled separately. | Phase 0 brief; correction review |
| C-08 | Frontend talks only to the Bullion backend; provider credentials stay on the backend. | Phase 0 brief |
| C-09 | Provenance and simulated/real/delayed status in API and WebSocket payloads. | Phase 0 brief |
| C-10 | Shared simulation state between historical and live simulated feeds. | Phase 0 brief |
| C-11 | Bullion is the source of truth for its paper ledger; paper execution depends explicitly on a canonical quote, which `OrderService` obtains from `QuoteSource` and passes with the order. There is one quote per order. | Phase 0 brief; amended by the owner 2026-12-24 |
| C-12 | 50 underlying companies; listings are not counted as companies. | Phase 0 brief |
| C-13 | Paper trading only; ₹10,00,000 initial capital per portfolio; simulated market orders with instant execution first. | Phase 0 brief; final decisions |
| C-14 | Real company/listing information from official NSE/BSE files, subject to their terms; simulated prices, history, charts and depth. No redistribution without the rights to do so. | Phase 0 brief; final decisions |
| C-15 | WebSockets for streaming. Redis and TimescaleDB optional, only when justified. | Phase 0 brief; correction review |
| C-16 | Monetary amounts stored in whole paise, never floating point (OQ-079), and shown to users in rupees. Floating point is allowed only for the simulator's internal state (OQ-088). | Phase 0 brief; final decisions; final correction pass |
| C-17 | Mermaid for diagrams; ADRs in `docs/adr/`. | Phase 0 brief |
| C-18 | Holdings are per security (ISIN), shared across exchanges (OQ-015). | Correction review, 2026-12-23 |
| C-19 | Seven configurable simulated charges with versioned schedules and a stored breakdown (OQ-021). | Correction review, 2026-12-23 |
| C-20 | The five provider interfaces are independently replaceable; a central data-mode policy decides which combinations may run (OQ-075). Paper trading is Bullion-owned; real brokerage is a separate bounded context. | Correction reviews, 2026-12-23 |
| C-21 | Docker for local infrastructure and GitHub Actions for CI, both from the beginning of development (OQ-080). MIT licence (OQ-076). | Final Phase 0 decisions, 2026-12-23 |
| C-22 | Real and simulated market data strictly separated; simulated by default (OQ-075). | Final Phase 0 decisions, 2026-12-23 |
| C-23 | Original simulated indices Bullion 50 and Bullion 30, with no implied affiliation (OQ-005). | Final Phase 0 decisions, 2026-12-23 |
| C-24 | Official NSE and BSE holiday calendars; prices unchanged on holidays (OQ-072). | Final Phase 0 decisions, 2026-12-23 |
| C-25 | Email and password accounts, six-digit email verification before trading (OQ-086), password reset, 15-minute Ed25519-signed access tokens, sliding 30-day refresh sessions with rotation, per-device revocation and reuse detection (OQ-010 to OQ-012). | Final Phase 0 decisions; final correction pass |
| C-26 | Same account on several Android devices; the backend holds all account data. | Final Phase 0 decisions, 2026-12-23 |
| C-27 | Complete portfolio reset that keeps watchlists and preferences (OQ-018); archived portfolios readable in Portfolio History (OQ-087). Distinct from account deletion, which deletes trading data (OQ-041). | Final Phase 0 decisions; final correction pass |
| C-28 | Explicit WebSocket message contract, as JSON Schema generated from Rust message types (OQ-089), with automated tests plus manual Android testing (OQ-062). | Final Phase 0 decisions; final correction pass |
| C-29 | Local development on the developer's computer; cloud backend before external distribution (OQ-040); direct APK downloads, with Google Play outside the initial scope (OQ-043). | Final Phase 0 decisions, 2026-12-23 |
| C-30 | Repository layout with six Rust crates: `domain`, `application`, `simulator`, `infrastructure`, `api`, `server` (OQ-060). | Final correction pass, 2026-12-23 |
| C-31 | REST contract generated by utoipa into `contracts/openapi.json`, TypeScript contracts generated by `openapi-typescript`, with a CI drift check (OQ-061). RFC 9457 errors with a stable `code` (OQ-063). UUIDv7 through an `IdGenerator` port (OQ-064). | Phase 2 start, 2026-12-24 |
| C-32 | The Phase 3 gate (OQ-019, OQ-044, OQ-065, OQ-098) and eleven technical decisions for the database, registration, deletion and authentication, listed in section G. | Phase 3 planning review, 2026-12-27 |
| C-33 | The sequence of the eight milestones of Phase 3 (M1 to M8) in [DEVELOPMENT_ROADMAP](DEVELOPMENT_ROADMAP.md#milestones-of-phase-3). It approves no milestone plan and does not start Phase 3. | Owner's approval, 2026-12-27 |
| C-34 | The plan of M1 of Phase 3 with the details M1-1 to M1-10, listed in section G. | M1 plan review, 2026-12-27 |
| C-35 | The plan of M2 of Phase 3 with the details M2-1 to M2-10, listed in section G. | M2 plan review, 2026-12-28 |
| C-36 | The plan of M3 of Phase 3 with the decisions M3-1 to M3-11, listed in section G. | M3 plan review, 2026-12-28 |
| C-37 | The plan of M4 of Phase 3 with the decisions M4-0 to M4-10, listed in section G. | M4 plan review, 2026-12-29 |
| C-38 | The plan of M5 of Phase 3 with the decisions M5-1 to M5-14 and the details D1 to D3, listed in section G. | M5 plan review, 2026-12-30 |
| C-39 | The plan of M6 of Phase 3 with the decisions M6-1 to M6-15, listed in section G. | M6 plan review, 2026-12-30 |
| C-40 | The plan of M7 of Phase 3 with the decisions M7-1 to M7-14 and the details M7-D1 to M7-D8, listed in section G. | M7 plan review, 2026-12-31 |

## B. Product scope

| ID | Question | Status | Current position | Impact / docs | Needed by |
|---|---|---|---|---|---|
| OQ-001 | Support both NSE and BSE in the MVP? | **Confirmed** | Yes (C-02). | Instrument master, holdings | Decided |
| OQ-002 | Which companies does Bullion cover? | **Confirmed** | 50 real Indian companies from different sectors, with verified names, symbols, ISINs and listing identifiers. The exact list is OQ-082. | Instrument master, simulation parameters | Decided 2026-12-23 |
| OQ-003 | Should the MVP cover equities only? | Proposed | Yes; ETFs, SME and F&O excluded. | REQUIREMENTS §3 | Phase 4 |
| OQ-004 | Should indices be displayed but not tradable? | Proposed | Yes. | DB `instruments`, API | Phase 4 |
| OQ-005 | What are the simulated indices called? | **Confirmed** | Bullion 50 (50 companies) and Bullion 30 (30 companies): original, simulated, with no implied NSE or BSE affiliation. Official names or data later need permission or licensing. Constituents and calculation are OQ-090. | MARKET_SIMULATION §7.3 | Decided 2026-12-23 |
| OQ-006 | Should futures and options (F&O) be excluded? | Proposed | Excluded from the MVP. | Would need contracts, expiries, margins and lot sizes | Phase 4 |
| OQ-013 | Which cost method does P&L use? | **Confirmed** | Weighted-average cost. | DB holdings, API, domain | Decided 2026-12-23 |
| OQ-014 | Should short selling be disallowed? | Proposed | No short selling; sells limited to held quantity. | ORD rules | Phase 7 |
| OQ-015 | What does a holding belong to? | **Confirmed** | A security, identified by ISIN. Listings of the same ISIN share a holding; different ISINs never do. Users choose the exchange when ordering, and may buy on one and sell on another. Orders and trades keep the listing. | DATABASE_DESIGN §3.1, §4; API §5.8 | Decided 2026-12-23 |
| OQ-016 | How many accounts and portfolios does a user have? | **Confirmed** | One virtual account with one active portfolio. The design must allow several portfolios later without requiring them now. | DATABASE_DESIGN §4.4; ADR-0007 | Decided 2026-12-23 |
| OQ-017 | Should trades settle immediately, without simulating T+1? | Proposed | Yes. | ACCT rules | Phase 7 |
| OQ-018 | Can a portfolio be reset? | **Confirmed** | Yes, completely: ₹10,00,000 balance, holdings cleared, open orders cancelled, P&L statistics reset, and earlier orders and trades removed from the normal views. They stay readable in Portfolio History (OQ-087). Watchlists and app preferences are kept. | DATABASE_DESIGN §4.8; API §5.7; ADR-0007 | Decided 2026-12-23 |
| OQ-019 | How many watchlists, and how much in each? | **Confirmed** | At most 10 watchlists per user and 50 securities per watchlist. Registration creates one named `Watchlist`. Users can create, rename and delete watchlists. A security appears at most once in a watchlist, but may be in several. Deleting a watchlist deletes no security and no holding. What an entry is, and which watchlists can be deleted, is OQ-099. | API §5.6; DATABASE_DESIGN §4.3; REQUIREMENTS §7 | Decided 2026-12-27 |
| OQ-020 | What happens to orders outside market hours? | Proposed | Rejecting orders while the market is closed is Confirmed through OQ-072. Still proposed: rejecting immediately with `MARKET_CLOSED` rather than queuing the order, and the normal session of 09:15–15:30 IST. | MARKET_SIMULATION §9 | Phase 5 |
| OQ-021 | Which charges are simulated, and how are they recorded? | **Confirmed** | Seven components: brokerage, STT, exchange transaction charges, SEBI turnover fee, stamp duty, GST and DP charges. Each configurable by rate, rule and side; stored per trade with its schedule version; P&L shown gross and net. Rates: OQ-077. Allocation method: OQ-078. | ARCHITECTURE §11.6; DATABASE_DESIGN §4.5; API §5.8 | Decided 2026-12-23 |
| OQ-077 | What are the verified charge rates, the GST base, minimums, and rounding rules? | Deferred | Verified against official sources while the trading engine is implemented. Until then rates are illustrative and marked so. Half-up rounding to paise per component is proposed. | `charge_schedules`, `charge_rules` | During Phase 7 |
| OQ-078 | How do purchase charges enter cost and P&L? | **Confirmed** | Average cost excludes charges. Purchase charges are tracked separately and allocated to realised P&L as shares are sold; selling charges are included in net realised P&L; nothing is counted twice. Total cost is stored, not a rounded average. | DATABASE_DESIGN §4.4; API §5.8 | Decided 2026-12-23 |
| OQ-081 | Which listing prices a security for valuation and indices? | **Confirmed** | NSE first, BSE as fallback. Not switched because of a stale price (Proposed detail). | DATABASE_DESIGN §4.2.1; MARKET_SIMULATION §7.3 | Decided 2026-12-23 |
| OQ-022 | Should orders fill in full at the best ask (buy) or best bid (sell)? | Proposed | Yes; book walking and partial fills deferred. | MARKET_SIMULATION §10 | Phase 7 |
| OQ-023 | How many price levels of market depth? | Proposed | Five levels per side. | API, simulator | Phase 5 |
| OQ-024 | Which candle intervals, and how much history? | Proposed | `1m`,`5m`,`15m`,`1h`,`1d`; 2 years daily; 30 trading days of 1-minute, which also limits `5m`, `15m` and `1h`. | DB, API, simulator | Phase 5 |
| OQ-025 | Are the performance and scale targets right? | Proposed | See [REQUIREMENTS §13](REQUIREMENTS.md#13-non-functional-requirements). | Load tests, hosting size | Phase 9 |
| OQ-026 | Paper orders do not move simulated prices or consume depth? | Proposed | Yes. | Simulator | Phase 5 |
| OQ-027 | Should every simulated tick be stored? | Proposed | No; persist completed candles and trades only. | DB | Phase 5 |
| OQ-028 | Are corporate actions (splits, bonuses, dividends, ISIN changes) out of scope? | Proposed | Yes. | Holdings, charts, security identity | Phase 5 |
| OQ-012 | Are email verification and password reset included? | **Confirmed** | Yes. Verification is required before placing paper trades; reset uses the registered email. The email service is OQ-085. | ARCHITECTURE §9; ADR-0006 | Decided 2026-12-23 |
| OQ-082 | Which exact 50 companies, and their verified reference-data import? | Deferred | Chosen in Phase 4, across sectors, after the source files' terms are reviewed. | Instrument master | During Phase 4 |
| OQ-090 | What are the constituents, weights, base values and calculation of Bullion 50 and Bullion 30? | Deferred | Finalised in the implementation phase. MARKET_SIMULATION §7.3 holds a proposed method. | `index_constituents`, simulator | During Phase 5 |
| OQ-087 | What happens to portfolios archived by a reset? | **Confirmed** | They are accessible in a read-only Portfolio History section. They are kept until the account is deleted. | DATABASE_DESIGN §4.8; API §5.7; ADR-0007 | Decided 2026-12-23 |
| OQ-099 | Is a watchlist entry a security or a listing, and which watchlists can be deleted? | **Confirmed** | An entry is a listing that the user selected, on NSE or BSE, together with its security (ISIN). A watchlist never contains the same security twice, not even through two listings; different watchlists may. The default watchlist can be renamed, and deleted if another one exists; another existing watchlist then becomes the default. The last remaining watchlist cannot be deleted. Which one becomes the default, and how the user chooses it, was decided in OQ-103. | DATABASE_DESIGN §4.3; API §5.6; REQUIREMENTS §7 | Decided 2026-12-27 |
| OQ-103 | Which watchlist becomes the default when the default one is deleted, and can the user choose the default? | **Confirmed** | The user can make any of their existing watchlists the default. If the default one is deleted, the first remaining watchlist in the saved display order becomes the default automatically, without a further selection dialog. The last remaining watchlist cannot be deleted. | API §5.6; DATABASE_DESIGN §4.3; REQUIREMENTS §7 | Decided 2026-12-27 |

## C. Identity and security

| ID | Question | Status | Current position | Impact | Needed by |
|---|---|---|---|---|---|
| OQ-010 | How do users sign in? | **Confirmed** | Email and password with Argon2id; JWT access token plus refresh token. The same account works on several Android devices. No phone OTP. | Auth endpoints, identity tables | Decided 2026-12-23 |
| OQ-011 | Which JWT algorithm, and how long do tokens and sessions last? | **Confirmed** | Ed25519, private key on the backend only. The token names the algorithm `Ed25519`, not `EdDSA` (M3-9). Access tokens last 15 minutes. Refresh sessions are **sliding**: 30 days, extended on every successful refresh. Refresh tokens rotate, reuse is detected, and each device can be revoked separately. Logout revokes the session. Tokens are kept in Android secure storage. | ARCHITECTURE §9; ADR-0006 | Decided 2026-12-23 |
| OQ-068 | How does a WebSocket connection authenticate? | Proposed | First-frame `auth` message; re-auth frame before expiry; no tokens in URLs. | WebSocket protocol; token exposure in logs | Phase 6 |
| OQ-085 | Which email delivery service is used? | Deferred | Hidden behind the `EmailSender` port; development uses a local adapter. Needed before anyone else uses the app, because trading requires a verified email. OQ-112 must be decided before a real service is enabled. | Registration, password reset, privacy notice | Before external distribution (Phase 10) |
| OQ-086 | How does a user verify their email address? | **Confirmed** | With a six-digit code typed into the app, with expiry, resend cooldown, attempt limits and secure handling. The numeric limits, and the same mechanism for password reset, were Confirmed on 2026-12-28 (OQ-100). | ARCHITECTURE §9.2; `email_codes`; auth endpoints | Decided 2026-12-23 |
| OQ-044 | Is the app limited to adults (18+), and how is age confirmed? | **Confirmed** | 18+ only. Registration requires an explicit self-declaration; no date of birth is collected. ⚖ Legal review of whether this is enough is mandatory before any public release (OQ-042). | Registration flow; children's-data duties under the DPDP Act | Decided 2026-12-27 |
| OQ-100 | What are the exact numbers and rules of the security policy? | **Confirmed** | Those of [ADR-0010](adr/0010-security-policy.md), approved as M3-1 to M3-5 and M3-8 to M3-10. A password reset uses the same kind of code with its own purpose. Two known gaps need a review (OQ-105). Only the limit for placing orders stays Proposed, until Phase 7. | Registration, login, email codes, password reset | Decided 2026-12-28 |
| OQ-101 | How is it guaranteed that production cannot activate the development email adapter? | **Confirmed** | Option A: a Cargo feature that a release build refuses, with five further safeguards and a CI check of the real release programs ([ADR-0010](adr/0010-security-policy.md#development-email-oq-101)). Only release builds made by CI may be deployed. | `EmailSender`; build and CI; configuration | Decided 2026-12-28 |
| OQ-105 | Are the two known gaps of the security policy acceptable for a public release? | Deferred | **The review is mandatory before any public release** (Confirmed by the owner 2026-12-28). **1.** Failed logins never disable an account, a deliberate exception to NIST SP 800-63B-4 §3.2.2. **2.** Known leaked passwords are not blocked: the own blocklist catches only a small part of them. An online check with Have I Been Pwned is the likely answer to the second and needs its own approval. Until then, no document claims conformance with the standard for them. | [ADR-0010](adr/0010-security-policy.md#two-gaps-to-review-before-a-public-release); login; registration | Before any public release (Phase 10) |
| OQ-106 | Which proxy may tell the server the address of a client, and how? | Proposed | Until this is decided, the server trusts none and uses the address of the TCP connection (Confirmed, M4-3). Suggested: a setting with the exact addresses of the trusted proxies; the last address that such a proxy added counts, and everything before it is ignored. The rule depends on the hosting provider (OQ-083). Without it, all users behind a proxy share one limit. | [ADR-0010](adr/0010-security-policy.md#the-address-of-the-client); rate limits | Before the server is hosted |
| OQ-107 | May registration reveal that an email address is registered? | Deferred | Today it does, with `409` (Confirmed for now, M4-1). **The review is mandatory before any public release.** Alternative: the same answer for every address, and the result by email. That needs a working email service (OQ-085) and changes how a new user gets the first session. | [ADR-0010](adr/0010-security-policy.md#registration-reveals-known-addresses); API §5.2 | Before any public release (Phase 10) |
| OQ-108 | When are accounts removed whose email address was never verified? | Deferred | Today never. Anyone can register the address of somebody else. The address stays taken, although its owner can take the account over with a password reset. Such accounts also pile up: one IP can create 10 a minute. | [ADR-0010](adr/0010-security-policy.md); `users` | Before any public release (Phase 10) |
| OQ-109 | Is the remaining way to block a password reset acceptable? | Deferred | One network can no longer use up the whole daily allowance of a user (Confirmed, M6-1), but somebody with several networks can still keep a user who forgot the password out. A long reset code without a limit on attempts would solve half of it. | [ADR-0010](adr/0010-security-policy.md#blocking-the-reset-of-another-user) | Before any public release (Phase 10) |
| OQ-110 | Does a user get an email when their password was changed? | Deferred | Today not. If somebody takes over a mailbox, the owner notices the reset only because their devices are signed out. It needs a second kind of email. | [ADR-0006](adr/0006-authentication-and-sessions.md#codes-and-password-reset-as-built-in-m6); `EmailSender` | Before any public release (Phase 10) |
| OQ-111 | How does somebody delete an account who cannot sign in? | Deferred | Today there is no way. A deletion needs a live session and the current password (Confirmed, M7-2). Whoever can read the emails of the account can first replace the password. ⚖ Review. | [ADR-0006](adr/0006-authentication-and-sessions.md#deletion-and-clean-up-as-built-in-m7); privacy notice | Before any public release (Phase 10) |
| OQ-112 | How is the number of emails to one address limited after a deletion, also across restarts? | Deferred | Not at all today: the limits hold for a user (Confirmed for M7, M7-9). Somebody can register an address, delete the account and register it again; each round sends one email and starts all counters again. A lasting count probably needs some trace of the address after the deletion, which touches OQ-041 and OQ-042. | [ADR-0010](adr/0010-security-policy.md#email-codes); `EmailSender` (OQ-085) | Before a real email service is enabled, and before any public release (Phase 10) |

## D. Data, licensing and compliance

| ID | Question | Status | Current position | Impact | Needed by |
|---|---|---|---|---|---|
| OQ-030 | Where does real company and listing data come from? | **Confirmed** | Official NSE and BSE reference files, behind `InstrumentProvider`, subject to their access and usage terms. The terms are not reviewed yet; that is done in Phase 4 before import. ⚖ Review. | Legality and accuracy of the instrument master | Decided 2026-12-23 |
| OQ-031 | Should licensed live market data be added? | Deferred | Simulated only. Real live data needs exchange/vendor licensing and SEBI real-time-data restriction review ([COMPLIANCE §4](COMPLIANCE_AND_DATA.md#4-market-data-licensing-and-redistribution)). SEBI's May 2024 circular restricts real-time sharing. | `REAL_LIVE` adapter; licence cost; whether real prices may be shown at all | Post-MVP |
| OQ-032 | Should licensed historical market data be added? | Deferred | Synthetic only; evaluate candidates with the checklist in COMPLIANCE §4.4 and the 30-day rule in §4.2. | `REAL_HISTORICAL` adapter; chart realism. Can be introduced without a live licence, with live data switched off, but not beside simulated live data (OQ-075) | Post-MVP |
| OQ-033 | Should news be integrated? | Deferred | Optional, subject to provider terms. | New data type, screens and licence terms | Post-MVP |
| OQ-034 | Should company logos be shown? | Proposed | Excluded from the MVP. | Visual design; trademark risk | Phase 8 |
| OQ-041 | What happens to a user's data when they delete their account? | **Confirmed** | Portfolio, orders, trades, holdings, cash ledger and associated data are deleted. Only records independently required by an applicable legal or security obligation are kept. No blanket one-year retention is assumed. Which obligations apply needs verification and legal review (OQ-042). ⚖ Review. | DATABASE_DESIGN §4.8; COMPLIANCE §8.4; ADR-0007 | Decided 2026-12-23 |
| OQ-042 | When is professional legal and licensing review obtained? | Deferred | **Outstanding.** Required before any use of real market data, and mandatory before any public release, which includes publishing an APK (Confirmed by the owner 2026-12-27). Covers data terms, the 18+ self-declaration (OQ-044), the privacy notice and consent record, retention obligations, and trademarks. | Whether a public release is safe | Before Phase 10 |
| OQ-043 | How is the Android app distributed? | **Confirmed** | Direct APK downloads; GitHub Releases can be used. Google Play is outside the initial scope. Installation and update steps are documented. Details are OQ-084. | ARCHITECTURE §18 | Decided 2026-12-23 |

## E. Architecture and engineering

| ID | Question | Status | Current position | Impact | Needed by |
|---|---|---|---|---|---|
| OQ-060 | What is the repository and crate layout? | **Confirmed** | `backend/`, `mobile/`, `contracts/`, `docker/`, `.github/workflows/` and `docs/`. Six Rust crates: `domain`, `application`, `simulator`, `infrastructure`, `api`, `server`, with dependencies pointing inward and `server` as the composition root. No further crates without need. See [ARCHITECTURE §16](ARCHITECTURE.md#16-repository-layout-confirmed-oq-060). | Every backend file's location; ADR-0001; ADR-0004 | Decided 2026-12-23 |
| OQ-061 | How is the REST contract generated and shared with the app? | **Confirmed** | utoipa generates `contracts/openapi.json`; `openapi-typescript` generates the TypeScript contracts; CI checks both for drift. | Contract drift between backend and app | Decided 2026-12-24 |
| OQ-062 | Is the WebSocket message contract explicit and tested? | **Confirmed** | Yes: an explicit contract with automated contract tests, plus manual Android testing. The format is decided in OQ-089. | API §7; test suites | Decided 2026-12-23 |
| OQ-089 | In what format is the WebSocket contract written and shared? | **Confirmed** | JSON Schema generated from the Rust message types. TypeScript types are generated from the schema. Library choices are made in Phase 6. | API §2, §7; `contracts/` | Decided 2026-12-23 |
| OQ-063 | What format do API errors use? | **Confirmed** | RFC 9457 Problem Details with a stable application error `code`. | Every error response and client error handling | Decided 2026-12-24 |
| OQ-064 | How are primary keys generated? | **Confirmed** | UUIDv7, generated by the application through an `IdGenerator` port. | Primary keys in every table; index locality | Decided 2026-12-24 |
| OQ-091 | How do order, settlement and account code share one locked transaction, and who writes each table? | **Confirmed** | A unit of work whose financial repositories exist only after the account is locked. An application-level `SettlementService` writes the trade, ledger, holding and portfolio changes together; `AccountProvider` handles the account and its lock and never writes trades. The detailed interfaces are OQ-095. See [ADR-0008](adr/0008-unit-of-work-and-account-lock.md). | Port design; ADR-0004 | Decided 2026-12-24 |
| OQ-092 | How do stubs and `/ready` report what does not work? | **Confirmed** | Capabilities state only what works now; stubs report `UNAVAILABLE` and return `Unsupported`. `/ready` reports server readiness and feature availability separately. | ARCHITECTURE §6.5, §7.6; API §5.1 | Decided 2026-12-24 |
| OQ-093 | What are the server settings and bind addresses? | **Confirmed** | `HTTP_BIND_ADDR`, `LOG_LEVEL`, `LOG_FORMAT`. `127.0.0.1:8080` on the developer's computer, `0.0.0.0:8080` in a container. | ARCHITECTURE §7.1 | Decided 2026-12-24 |
| OQ-094 | Which rejection codes exist, and what do the unclear ones mean? | **Confirmed** | Eight codes, listed in API §5.9. Zero quantity never creates an order; a wrong lot size is stored as `INVALID_QUANTITY`. An execution timeout with an unknown outcome is not automatically `EXECUTION_PROVIDER_ERROR`. `PRICE_BAND_BREACH` is not added yet. | API §5.9; order state machine | Decided 2026-12-24 |
| OQ-095 | Which interfaces enforce the ownership rules of OQ-091? | **Confirmed** | `AccountProvider` is split into order access, management and queries; `OrderService` receives only order access. It gets a locked transaction with orders, read-only data, `commit` and a sealed settlement handle that only `SettlementService` can open. The account adapter obtains transactions from a typed `AccountPersistence` port that no service receives; nothing is downcast. See [ADR-0008](adr/0008-unit-of-work-and-account-lock.md). | Port design; every order and account transaction | Decided 2026-12-25 |
| OQ-096 | How does the HTTP server treat slow clients, large bodies and a request to stop? | **Confirmed** | Headers must be complete within 10 s; a body may pause for 10 s and have 64 KiB; no time limit for handlers. When asked to stop, the server refuses new connections at once and gives running requests 8 s. An own connection loop with `hyper` and `hyper-util` enforces this. | ARCHITECTURE §7.3, §13; API §3.5 | Decided 2026-12-26 |
| OQ-097 | How does the REST contract represent growing enums, missing values and shared responses? | **Confirmed** | Growing enums use `x-extensible-enum` and accept any string in TypeScript. Optional fields are left out, never `null`. Every operation lists bare `400`, `414` and `431` and a `500` problem; there is no `default` response. | API §2.1; `contracts/` | Decided 2026-12-26 |
| OQ-098 | How does the account code of Phase 3 work without the tables of Phase 7? | **Confirmed** | Phase 3 implements only the account operations it needs and creates no table of Phase 7. `portfolio_reset` stays `false`, and the contract tests that wait for Phase 7 are listed by name in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md#contract-tests-in-phase-3-and-phase-7). An operation without a table returns `Unsupported` (M2-1). | ADR-0008; DATABASE_DESIGN §4.4; contract tests; first migrations | Decided 2026-12-27 |
| OQ-065 | How do amounts appear in API and WebSocket messages? | **Confirmed** | As decimal rupee strings, such as `"10000.00"`, converted exactly from paise. The Rust domain and the database keep whole paise (OQ-079). Financial calculations in the app must be exact decimal ones, never JavaScript `number` arithmetic. | Every payload with an amount | Decided 2026-12-27 |
| OQ-102 | Through which interface is an account deleted? | **Confirmed** | Through the port `UserDeletion` with one operation, which calls a database function that finds and locks the account of the user, checks, and deletes everything in one transaction. No service receives the lock or the ID of the account. The order of the checks and that of the locks are separate rules, and an error says whether it is a defect ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#deleting-an-account)). | ADR-0007; ADR-0008; ownership check | Decided 2027-01-01 |
| OQ-104 | Should PostgreSQL itself enforce that a portfolio's cash equals the sum of its ledger entries? | Proposed | Today tests prove it, and a periodic check is planned; PostgreSQL would accept a balance without an entry (M2-5). Options: a check at the commit by a trigger, a check in the adapter before the commit, or tests and the periodic check alone. A check at the commit needs the entries of trades, and contract cases that change cash without an entry would have to change. A deletion removes the ledger and its portfolio in one transaction. A check at the commit must accept a portfolio that no longer exists. | DATABASE_DESIGN §4.4; ADR-0008; contract tests | Phase 7, before its plan is approved |
| OQ-066 | Is Redis needed? | Deferred | Only for multi-instance fan-out, shared rate limits or a measured cache need (ARCHITECTURE §15). | Horizontal scaling; extra infrastructure | When justified |
| OQ-067 | Is TimescaleDB needed? | Deferred | Not needed at estimated volumes. | Candle storage; extra infrastructure | When justified |
| OQ-069 | What are the simulator's default parameters (seed, volatility tiers, liquidity tiers, tick rate)? | Proposed | MARKET_SIMULATION §3–§7. | How plausible charts look; golden tests | Phase 5 |
| OQ-070 | How are daily price bands simulated? | Proposed | 20% default band, configurable per instrument; simplified clamping. | Simulated price limits; one-sided order books | Phase 5 |
| OQ-071 | What happens during the pre-open session? | Proposed | No call auction; orders rejected during pre-open. | Orders and quotes between 09:00 and 09:15 IST | Phase 5 |
| OQ-072 | Which market-holiday calendar does the simulator follow? | **Confirmed** | The official NSE and BSE calendars, handled separately per exchange. Trading respects closures and prices do not change on holidays. The lists are verified during simulator implementation. | MARKET_SIMULATION §9.1 | Decided 2026-12-23 |
| OQ-073 | How does demo mode behave? | Proposed | Trading day is the IST calendar day, 24 hours, every day; candles cover all of it. Off by default and meant for testing, because it does not follow the holiday calendar. Set per deployment; never mixed with exchange mode in one database; persistent banner. | Candles, day P&L, testing outside market hours | Phase 5 |
| OQ-074 | Does search need the `pg_trgm` extension? | Proposed | Optional; a sequential scan is adequate for about 100 instruments. | Search speed and ranking | Phase 4 |
| OQ-075 | May real and simulated market data be used together? | **Confirmed** | No. A central data-mode policy refuses any combination of real and simulated historical and live data, and nothing is mixed silently. The provider interfaces remain independently replaceable: no adapter has to be replaced because another was. Provenance and freshness are always shown. Simulated is the default for the initial release. | ARCHITECTURE §7.5; ADR-0002 | Decided 2026-12-23 |
| OQ-079 | How are monetary amounts stored and rounded? | **Confirmed** | As integer paise, with no floating point and no silent rounding. Precision for prices, percentages and other values is defined in DATABASE_DESIGN §2. (Until this update, this ID also covered the simulator's hidden state, now OQ-088.) | All financial columns and arithmetic; ADR-0005 | Decided 2026-12-23 |
| OQ-088 | May the simulator use floating point for its internal state? | **Confirmed** | Yes, inside the simulator crate only. Monetary amounts always use integer paise, and users always see rupees. | MARKET_SIMULATION §11; ADR-0005; golden tests | Decided 2026-12-23 |
| OQ-080 | Are Docker and GitHub Actions used? | **Confirmed** | Yes, both from the beginning of development. Docker for local infrastructure, especially PostgreSQL. CI progressively covers Rust checks, type checking, linting, tests and build verification. | Local setup, CI, deployment | Decided 2026-12-23 |
| OQ-076 | What licence does the repository use? | **Confirmed** | MIT, for Bullion's own code and documentation. | Reuse of the code | Decided 2026-12-23 |
| OQ-040 | Where does the backend run? | **Confirmed** | On the developer's computer during development. The Rust backend and PostgreSQL move to the cloud before external distribution. The provider is OQ-083. | ARCHITECTURE §18 | Decided 2026-12-23 |
| OQ-083 | Which hosting provider, and at what maximum cost? | Deferred | Chosen during deployment planning. | Cost, availability, deployment pipeline | Before Phase 10 |

## F. Mobile

| ID | Question | Status | Current position | Impact | Needed by |
|---|---|---|---|---|---|
| OQ-050 | Which chart library? | Deferred | Select after an Expo-compatibility evaluation (native Skia-based vs WebView-based); the licence and attribution of each candidate must be checked. | Chart features, performance, Expo workflow | Phase 8 |
| OQ-051 | Which libraries manage server and client state? | Deferred | Candidates: TanStack Query for REST state; a minimal store for WebSocket state. | App data flow and caching | Phase 8 |
| OQ-052 | What is the minimum Android version? | Proposed | Android 10+ (subject to the Expo SDK's minimum). | Device coverage | Phase 8 |
| OQ-053 | Expo Go or development builds? | Deferred | Depends on OQ-050; native chart libraries may require a development build (EAS). | Build and testing workflow | Phase 8 |
| OQ-054 | Which JavaScript package manager? | **Confirmed** | npm, with npm Workspaces. | Lockfile, monorepo tooling, CI caching | Decided 2026-12-23 |
| OQ-084 | How is the APK signed, versioned and published, and how is Android developer verification handled? | Deferred | Requirements are in ARCHITECTURE §18.1. Google plans global verification in 2027, which affects apps installed outside Google Play. | Whether users can install and update the app | Before Phase 10 |

## G. Technical decisions for Phase 3

**Confirmed** by the owner on 2026-12-27, during the planning of Phase 3. The documents cite them as `P3-Dn`. Details that a decision does not mention stay Proposed and are settled in the plan of the milestone.

| ID | Decision | Recorded in |
|---|---|---|
| P3-D1 | The backend does not start if PostgreSQL is unavailable. If the database is lost later, `/ready` returns `503`. | [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md) |
| P3-D2 | A separate, explicit command applies migrations. The backend refuses to start with an outdated schema. | ADR-0009 |
| P3-D3 | `AccountProvider` reports partial availability: supported operations work, and `portfolio_reset` is `false` until Phase 7. | [ADR-0008](adr/0008-unit-of-work-and-account-lock.md) |
| P3-D4 | Registration is one atomic transaction. It creates the identity, the virtual account, the portfolio, the initial ₹10,00,000 credit, the default watchlist and the first auth session. | ADR-0008 |
| P3-D5 | Account deletion is a dedicated, narrowly scoped operation. It respects applicable retention requirements and the integrity of the ledger. Its interface is OQ-102. | ADR-0008; [ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md) |
| P3-D6 | Migrations and the application use separate PostgreSQL roles. | ADR-0009 |
| P3-D7 | The data mode is stored in PostgreSQL in Phase 3 and read before the providers are approved. | ADR-0009; ARCHITECTURE §7.5 |
| P3-D8 | New third-party libraries are reviewed one by one in each milestone: version, maintenance, security and licence. | [DEVELOPMENT_ROADMAP](DEVELOPMENT_ROADMAP.md#phase-3--database-and-authentication) |
| P3-D9 | In development only, email codes may be written to a local file that Git ignores. Codes are never logged, and production must not be able to activate this adapter. How that is guaranteed is OQ-101. | [ADR-0006](adr/0006-authentication-and-sessions.md) |
| P3-D10 | The version of the accepted notice and the time of acceptance are recorded. A draft notice is not suitable for a public release. | ADR-0006; [COMPLIANCE_AND_DATA §8](COMPLIANCE_AND_DATA.md#8-personal-data-and-privacy) |
| P3-D11 | Security baseline: Argon2id, 15-minute access tokens, Ed25519 signatures with `kid`, sliding 30-day refresh sessions with rotation and reuse detection, six-digit verification codes, and a password reset that revokes every session. The numbers are OQ-100. | ADR-0006 |

### Details settled with the plan of M1

**Confirmed** by the owner on 2026-12-27, with two corrections: how `db:roles` handles passwords, and the wording of the security boundary. Recorded in [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md) unless noted.

| ID | Decision |
|---|---|
| M1-1 | Separate settings for port, name and password; the roles are fixed in the code. `PGOPTIONS` is refused. |
| M1-2 | No TLS yet. Only `127.0.0.1` is possible; remote databases are not supported until TLS and hosting are designed. |
| M1-3 | The migrations must match exactly. A newer schema is refused too. |
| M1-4 | The migration command is a second program, `migrate`, in the `server` crate. |
| M1-5 | Roles `bullion_migrator` and `bullion_app`, a repeatable script, and rights granted by name in each migration. |
| M1-6 | The data mode is recorded after the providers are approved and before the address is opened. The database allows one row. |
| M1-7 | The database is checked every five seconds. New names in the API: the check `DATABASE` and the status `FAILED`. |
| M1-8 | Tests that need PostgreSQL are marked `ignore` with a reason and are in files of their own. |
| M1-9 | CI uses the Compose file and the role script, not a service container ([ARCHITECTURE §17](ARCHITECTURE.md#17-testing-strategy)). |
| M1-10 | SQLx 0.9.1 with the features `macros`, `migrate`, `postgres`, `runtime-tokio` and `time`, and the tool `sqlx-cli` 0.9.1. Amended on 2026-12-28: also the feature `uuid`, without which the primary keys cannot be read or written. It adds no package. |

### Details settled with the plan of M2

**Confirmed** by the owner on 2026-12-28. Recorded in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md) unless noted.

| ID | Decision |
|---|---|
| M2-1 | An operation without a table returns `RepositoryError::Unsupported`; the `virtual` provider returns `AccountError::Unsupported`. Never an empty answer. |
| M2-2 | `users` has only `id`, and the server has no right on it. As planned, replaced by M4-5. |
| M2-3 | Columns that nothing fills or checks yet are left out and follow with their milestone ([DATABASE_DESIGN §4.4](DATABASE_DESIGN.md#44-accounts-module)). |
| M2-4 | PostgreSQL permits one initial credit per portfolio. One approved contract case was changed for this. |
| M2-5 | Tests prove that the cash equals the ledger sum. Whether PostgreSQL enforces it is OQ-104, which stays open for Phase 7. |
| M2-6 | The server may update only the columns of a portfolio that change, and of `accounts` only `account_kind`, which locking needs ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles)). |
| M2-7 | The clock returns whole microseconds, the precision of PostgreSQL. |
| M2-8 | At most 3 s for a locked account and 12 s for any answer of PostgreSQL. A `COMMIT` without an answer is `OutcomeUnknown`. |
| M2-9 | `infrastructure` logs the operation, the error code and the constraint of an unexpected database error, never PostgreSQL's text, which contains stored values. |
| M2-10 | Saving a portfolio with another capital or creation time is refused with `NotWritable`. One contract case was added. |

**Conditions of the approval.** OQ-104 stays unresolved until Phase 7. The use of all connections by one busy account must be dealt with in the plans of M4 and Phase 7 ([DEVELOPMENT_ROADMAP](DEVELOPMENT_ROADMAP.md#milestones-of-phase-3)). The ownership rules of ADR-0008 are unchanged.

### Details settled with the plan of M3

**Confirmed** by the owner on 2026-12-28. Recorded in [ADR-0010](adr/0010-security-policy.md).

| ID | Decision |
|---|---|
| M3-1 | Passwords of 15 to 128 code points after NFC. A blocklist of Bullion's own words, reproducible and with its limits documented, instead of data without a confirmed right to redistribute it. |
| M3-2 | Argon2id with 19 MiB, 2 passes and 1 lane; 4 at once, 16 waiting, for up to 2 seconds. |
| M3-3 | One active code for 10 minutes; 5 wrong attempts in 15 minutes and 20 in 24 hours, which a new code does not reset; comparison in constant time; one failure result. Emails: one in 60 seconds, 3 in an hour, 10 in a day. |
| M3-4 | Sliding windows; three layers for failed logins; nothing is evicted from a full limiter, and new keys share 10 times the limit of one; at most 256 MiB. The exception to NIST SP 800-63B-4 with its mandatory review (OQ-105). |
| M3-5 | A password reset uses the same kind of code, with its own purpose. |
| M3-6 | The development email adapter exists only behind a Cargo feature that release builds refuse (OQ-101). Only release builds made by CI are deployed. |
| M3-7 | Libraries: `argon2`, `ed25519-dalek`, `hmac`, `sha2`, `getrandom`, `base64` in `infrastructure`; `unicode-normalization` and `idna` in `domain`. |
| M3-8 | The key settings are checked if present and required once something uses them. `npm run auth:keys` replaces `.env` in nine steps with a verified backup. |
| M3-9 | The format and the checks of access tokens, `alg` = `Ed25519`, and old keys that end within 24 hours. |
| M3-10 | Email addresses are checked in nine steps, with the IDNA rules, and compared without regard to case. |
| M3-11 | Debug builds optimise only `argon2` and `blake2`. |

**Conditions of the approval.** The review of OQ-105 before a public release. OQ-104 stays open for Phase 7. The plan of M4 must deal with the address of the client behind a proxy and with the use of all database connections by one busy account; the plan of M6 with someone blocking the password reset of another user.

### Details settled with the plan of M4

**Confirmed** by the owner on 2026-12-29 with the third revision of the plan. The implementation is merged.

| ID | Decision |
|---|---|
| M4-0 | OQ-100 and OQ-101 stay Confirmed, unchanged. |
| M4-1 | Registration answers `409` for a registered email address. The review of what this reveals is OQ-107. |
| M4-2 | Registration creates only the first session and its refresh token, with the code of M3, and returns both tokens once. |
| M4-3 | The server trusts no proxy and uses the address of the TCP connection. The rule for hosting is OQ-106. |
| M4-4 | 6 connections for transactions, 4 for reads and 1 for the database check, 11 at most ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#connections)). |
| M4-5 | The tables, columns and rights of `0004_registration.sql` ([DATABASE_DESIGN §4.1](DATABASE_DESIGN.md#41-identity-module)). |
| M4-6 | The fields of a registration and the rules of the display name ([API_SPECIFICATION §5.2](API_SPECIFICATION.md#52-authentication)). |
| M4-7 | The error codes of both endpoints, including the new `SERVICE_UNAVAILABLE` ([API_SPECIFICATION §3.5](API_SPECIFICATION.md#35-errors)). |
| M4-8 | The changes to earlier decisions: narrow access to the records of a new user (ADR-0008), separate connections (ADR-0009), the address of the client and the session lifetime (ADR-0010), and a password check that also runs if the email address is invalid. |
| M4-9 | A draft notice with the version `draft-1` ([PRIVACY_NOTICE_DRAFT](PRIVACY_NOTICE_DRAFT.md)). It is not approved for a public release; OQ-042 stays outstanding. Replaced by `draft-2` (M5-12). |
| M4-10 | No idempotency key for a registration, and no automatic repetition by the server or the app. |

**Conditions of the approval.** Silent lines of transactions must be solved before the database moves to another machine. The plan of Phase 7 must add a limit for each account.

### Details settled with the plan of M5

**Confirmed** by the owner on 2026-12-30 with the third revision of the plan. The implementation is merged.

| ID | Decision |
|---|---|
| M5-1 | Strict reuse detection: a used refresh token that arrives again ends the session, also if one app sent two requests at once. Clients must send one refresh at a time ([ADR-0006](adr/0006-authentication-and-sessions.md#rules-for-clients)). |
| M5-2 | After a refresh with an unknown outcome, the server repeats nothing and writes nothing more. The client never sends the old token again, deletes its tokens and lets the user sign in. The old session may stay active. No recovery mechanism. |
| M5-3 | A detected reuse ends only the affected session. |
| M5-4 | Logout ends the current session, with the access token, and can be repeated. |
| M5-5 | The session list and ending a session need the caller's session to be live. Logout does not. |
| M5-6 | At most 100 logins wait for their delay. Further ones skip only the delay and keep every limit ([ADR-0010](adr/0010-security-policy.md#rate-limits-and-failed-logins)). |
| M5-7 | Migration `0005_sessions.sql` and exactly its rights ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles)). |
| M5-8 | An optional `device_label` at registration and login. A description only, never used for a decision. |
| M5-9 | The session list is read page by page, newest login first by `(created_at, id)`, 50 by default and 200 at most, with `is_current` for each session. It has no snapshot ([API_SPECIFICATION §3.4](API_SPECIFICATION.md#34-pagination)). |
| M5-10 | Failed logins are not stored in `audit_log`. The request log shows them without personal data. |
| M5-11 | Password hashes are not renewed before M6, and the server gets no right to change them. Settled by M6-3: they are not renewed at a login. |
| M5-12 | The draft notice becomes `draft-2` and names the new session data. It stays not reviewed and not approved. Replaced by `draft-3` (M6-14). |
| M5-13 | The amendments of ADR-0006, ADR-0008, ADR-0009 and ADR-0010. |
| M5-14 | The new error code `INVALID_CREDENTIALS`. M5 ignores expired and ended sessions and used tokens; M7 deletes them. |
| D1 | For a client, no answer to a refresh, or an unexpected `5xx`, is an unknown outcome like that of M5-2. |
| D2 | An invalid `limit` or `cursor` gives `422` and is never corrected. |
| D3 | The `api` crate gets the existing package `base64`, for the cursors. |

**Condition for the plan of M6:** a login with an old password must not create a session after a simultaneous password reset has ended the sessions. Met by M6-2.

### Details settled with the plan of M6

**Confirmed** by the owner on 2026-12-30 with the eighth revision of the plan. The implementation is merged.

| ID | Decision |
|---|---|
| M6-1 | One network gets at most 5 reset emails and 10 wrong reset codes for one user in 24 hours, silently and in memory, with 20,000 pairs in each table. When one is full, new pairs have only the limits of the user, which is an exception to M3-4 ([ADR-0010](adr/0010-security-policy.md#blocking-the-reset-of-another-user)). |
| M6-2 | A login stores its session only if the password hash is still the one that it compared ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#the-transaction-of-a-refresh)). |
| M6-3 | A login does not renew password hashes. |
| M6-4 | Migration `0006_email_codes.sql` and exactly its rights ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles)). |
| M6-5 | A registration stores the first verification code in its transaction, in addition to the records of P3-D4. |
| M6-6 | Emails are sent in the background: 100 places, 4 at once, 10 seconds, never repeated. A place is reserved before the transaction and becomes free by itself, also after a panic ([ADR-0010](adr/0010-security-policy.md#emails-in-the-background)). |
| M6-7 | `password/forgot` answers before it looks up the address. A later failure is only in the log. |
| M6-8 | Without an email adapter, `password/forgot` and "send another code" answer `503 EMAIL_UNAVAILABLE` to everyone, before any lookup. |
| M6-9 | A reset hashes the password first and then needs one transaction. A wrong code is reported only after it was counted. |
| M6-10 | Verifying again gives `200`. Verifying does not require that the session is still live. |
| M6-11 | A reset does not verify the address. |
| M6-12 | The audit actions `EMAIL_VERIFIED` and `PASSWORD_RESET`; no entry for requests and failures. |
| M6-13 | `EMAIL_CODE_HMAC_KEY` is required, also with `EMAIL_SENDER=none`. |
| M6-14 | The draft notice becomes `draft-3`. It stays not reviewed and not approved; OQ-042 stays outstanding. Replaced by `draft-4` (M7-13). |
| M6-15 | The new error codes `EMAIL_UNAVAILABLE` and `EMAIL_ALREADY_VERIFIED`; the amendments of ADR-0006, ADR-0008, ADR-0009 and ADR-0010. |

New questions: OQ-108, OQ-109 and OQ-110.

### Details settled with the plan of M7

**Confirmed** by the owner on 2026-12-31 with the third revision of the plan. M7 is implemented; the final verification (step 7) and the owner's approval are outstanding.

| ID | Decision |
|---|---|
| M7-1 | One narrow port and one database function delete a user. Settles OQ-102 ([ADR-0008](adr/0008-unit-of-work-and-account-lock.md#deleting-an-account)). |
| M7-2 | A deletion needs a valid access token, the current password, a live session and an unchanged password hash. |
| M7-3 | Wrong passwords at a deletion have the limits and the delay of the login, and count together with failed logins ([ADR-0010](adr/0010-security-policy.md#rate-limits-and-failed-logins)). |
| M7-4 | `DELETE /api/v1/me` with the password in the body. The new error code `PASSWORD_INCORRECT` with `422` ([API_SPECIFICATION §5.2](API_SPECIFICATION.md#52-authentication)). |
| M7-5 | A deletion locks the account, then the user, then every session by ID. |
| M7-6 | In the audit log, a deletion clears the IDs of user, session and request. One entry `ACCOUNT_DELETED` remains with only its ID, action and time. |
| M7-7 | Migration `0007_deletion_and_cleanup.sql` with five functions. The server may call them and gets no right to delete from a table ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#functions)). |
| M7-8 | Used tokens are removed after 30 days; sessions and codes 7 days after they expired; wrong attempts after 7 days ([ADR-0010](adr/0010-security-policy.md#removing-old-records)). |
| M7-9 | M7 adds no limit of emails by address. What is open is OQ-112. |
| M7-10 | The clean-up runs hourly inside the server, in bounded batches. |
| M7-11 | PostgreSQL's clock alone decides what is old. The functions of the clean-up have no parameters. |
| M7-12 | Accounts that were never verified stay (OQ-108). |
| M7-13 | The draft notice becomes `draft-4`. It stays not reviewed and not approved; OQ-042 stays outstanding. |
| M7-14 | How to delete an account without being able to sign in is OQ-111. |
| M7-D1 | The session of an audit entry must belong to its user, and its ID is cleared when the session is removed. Changes a detail of M5-7, where `session_id` had no foreign key ([DATABASE_DESIGN §4.7](DATABASE_DESIGN.md#47-audit)). |
| M7-D2 | An index on `audit_log (session_id)` where it is set. |
| M7-D3 | A user without an account is a defect: `500`, and nothing is deleted. |
| M7-D4 | A failure in the clean-up ends only its kind of records, not the run. |
| M7-D5 | The missing limit by address is recorded as OQ-112. |
| M7-D6 | First run 1 minute after the start; at most 500 records in a batch and 100 batches of each kind in a run. The hour of M7-10 counts from the end of a run. |
| M7-D7 | An index on the used refresh tokens. |
| M7-D8 | A deletion finds audit entries only by user, because M7-D1 makes a search by session pointless. |

Required by the owner in the review of the first step: an index on `auth_sessions (expires_at)`.

New questions: OQ-111 and OQ-112.

## Change log

| Date | Change |
|---|---|
| 2026-12-18 | Register created in Phase 0. |
| 2026-12-23 | Correction review. OQ-015 and OQ-021 Confirmed; OQ-041 changed to Requires decision; Docker and GitHub Actions moved from Confirmed to Proposed (OQ-080); OQ-077, OQ-078, OQ-079 and OQ-081 added. |
| 2026-12-23 | Final Phase 0 decisions. Confirmed: OQ-002, OQ-005, OQ-010 to OQ-013, OQ-016, OQ-018, OQ-030, OQ-040, OQ-041, OQ-043, OQ-054, OQ-062, OQ-072, OQ-075, OQ-076, OQ-078 to OQ-081. OQ-077 deferred to Phase 7. Added OQ-082 to OQ-090 for the parts that stay deferred or proposed. OQ-065 narrowed to the format used in messages. |
| 2026-12-23 | Final correction pass. Confirmed: OQ-060, OQ-086, OQ-087, OQ-088, OQ-089. OQ-011 corrected to a sliding 30-day session. OQ-075 reworded: independent providers with a central data-mode policy. |
| 2026-12-23 | Phase 0 approved by the owner; Phase 1 started. No decision status changed. |
| 2026-12-24 | Phase 1 approved by the owner; Phase 2 started. Confirmed: OQ-061, OQ-063, OQ-064. No other status changed. |
| 2026-12-24 | Phase 2 plan review. Approved by the owner: one quote per order (C-11 amended), refusing two `none` providers, `AccountProvider.capabilities()`, the transport-level error codes, and a `contracts/` npm workspace with its own TypeScript 5. Added OQ-091 to OQ-093 for the revised parts awaiting approval. |
| 2026-12-24 | Revised Phase 2 plan approved by the owner. Confirmed: OQ-091 (with a correction: settlement belongs to `SettlementService`, not `AccountProvider`), OQ-092, OQ-093. Milestone M1 authorised. |
| 2026-12-24 | Milestone M1 approved; M2 plan approved. Added and confirmed OQ-094. |
| 2026-12-25 | M3 plan review. The owner approved the port changes A1 to A7 (recorded in ADR-0002 and ADR-0008) subject to corrections to repository ownership, account locking and account creation. Added OQ-095 for the corrected interfaces. After a further review, OQ-095 replaced the run-time conversion with a typed persistence port and split `AccountProvider` into three parts. The code may use the interval and instrument-type names of OQ-003, OQ-004 and OQ-024, which stay Proposed. |
| 2026-12-25 | Final M3 design approved by the owner. Confirmed: OQ-095. Milestone M3 authorised. |
| 2026-12-25 | Milestone M3 approved; M4 plan approved. The owner's decisions are recorded in ADR-0008: the repository errors `MissingReference` and `NotWritable`, records of other accounts read as absent, and a test-only `test-support` feature with Tokio. The contract tests accept any price of the supplied quote, because OQ-022 stays Proposed. No status changed. |
| 2026-12-25 | Milestone M4 approved; M5 plan approved with decisions A1 to A8. Confirmed: the data-mode mechanism of ARCHITECTURE §7.5 for OQ-075, enforced by `ApprovedProviders`; the interface layer receives services, never ports; exact setting values, with no rejected value in messages. The database table for the mode stays Proposed. No status in this register changed. |
| 2026-12-26 | Milestone M5 approved; M6 plan approved with nine decisions. Added and confirmed OQ-096. Seven transport-level error codes are Confirmed (API §3.5). The `api` crate gets IDs and readiness from two services, and a check refuses ports in it. |
| 2026-12-26 | Milestone M6 approved; M7 plan approved with amendments A1 to A7. Added and confirmed OQ-097. |
| 2026-12-26 | Milestone M7 approved; M8 plan approved. The roadmap now divides the `virtual` account provider between Phases 3 and 7. Added OQ-098 as Proposed. No other status changed. |
| 2026-12-26 | Milestone M8 approved; Phase 2 approved by the owner as complete. Phase 3 is neither started nor approved. OQ-098 stays Proposed and is to be settled during the planning of Phase 3. No decision status changed. |
| 2026-12-27 | Phase 3 planning review. Confirmed by the owner: OQ-019, OQ-044, OQ-065, OQ-098 and the technical decisions P3-D1 to P3-D11 (section G, C-32). Legal review (OQ-042) is now mandatory before a public release. Added OQ-099 (requires decision) and OQ-100 to OQ-102 (Proposed) for what the decisions leave open. Phase 3 is neither started nor approved. |
| 2026-12-27 | Review of the Phase 3 planning documents. Confirmed by the owner: OQ-099, with one listing per security in a watchlist and the rules for deleting and replacing the default one. Added OQ-103 (Proposed) for the choice of the new default. Phase 3 is neither started nor approved. |
| 2026-12-27 | Confirmed by the owner: OQ-103. Users can choose their default watchlist, and deleting it promotes the first remaining one in the saved display order. Phase 3 is neither started nor approved. |
| 2026-12-27 | The owner approved the sequence of the eight Phase 3 milestones, M1 to M8 (C-33). No milestone plan is approved: M1 is planned and submitted for separate approval first. OQ-100 and OQ-101 stay open for the plan of M3, and OQ-102 for the plan of M7. The reference to OQ-103 in OQ-099 was updated. Phase 3 is neither started nor approved. |
| 2026-12-27 | M1 plan of Phase 3 approved by the owner with two corrections, after four assumptions were verified. Confirmed: M1-1 to M1-10 (section G, C-34). Milestone M1 authorised, and with it the start of Phase 3. M1 is implemented and awaits the owner's review; M2 is not authorised. |
| 2026-12-28 | M1 of Phase 3 merged. M2 plan approved by the owner. Confirmed: M2-1 to M2-10 (section G, C-35), and the SQLx feature `uuid` (M1-10 amended). Added OQ-104 (Proposed) for Phase 7. M2 is implemented and awaits the owner's review; M3 is not authorised. |
| 2026-12-28 | M2 of Phase 3 merged. M3 plan approved by the owner in its fourth revision. Confirmed: OQ-100, OQ-101 and M3-1 to M3-11 (section G, C-36). Added OQ-105 (Deferred): the review of two gaps, mandatory before a public release. M3 is implemented and awaits the owner's review; M4 is not authorised. |
| 2026-12-29 | M3 of Phase 3 merged. M4 plan approved by the owner in its third revision. Confirmed: M4-0 to M4-10 (section G, C-37); M4-5 replaces M2-2. Added OQ-106 (Proposed) and OQ-107 (Deferred). No other status changed. M4 is implemented and awaits the owner's review; M5 is not authorised. |
| 2026-12-30 | M4 of Phase 3 merged. M5 plan approved by the owner in its third revision. Confirmed: M5-1 to M5-14 and D1 to D3 (section G, C-38). "Refresh races" in ARCHITECTURE §9 changed from Proposed to Confirmed (M5-1, M5-2). No status of an open question changed. M5 is implemented and awaits the owner's review; M6 is not authorised. |
| 2026-12-30 | M5 of Phase 3 merged. M6 plan approved by the owner in its eighth revision. Confirmed: M6-1 to M6-15 (section G, C-39). The error codes `CODE_INVALID_OR_EXPIRED` and `CODE_RESEND_TOO_SOON` changed from Proposed to Confirmed. Added OQ-108, OQ-109 and OQ-110 (Deferred), each needed before a public release. No status of an earlier question changed; OQ-042 stays outstanding. M6 is implemented and awaits the owner's review; M7 is not authorised. |
| 2027-01-01 | Confirmed by the owner: OQ-102, with the port of the deletion, its three errors and its order of locks (ADR-0008 amended). No other status changed. The other documents about M7 follow with its last steps. |
| 2027-01-02 | M6 of Phase 3 merged on 2026-12-30. M7 plan approved by the owner on 2026-12-31 in its third revision; its decisions are now recorded as Confirmed: M7-1 to M7-14 and M7-D1 to M7-D8 (section G, C-40). Added OQ-111 and OQ-112 (Deferred). OQ-104 got a note and stays Proposed. No other status changed; OQ-042 and OQ-108 stay Deferred. M7 is implemented; the final verification (step 7) and the owner's approval are outstanding. M8 is not authorised. |

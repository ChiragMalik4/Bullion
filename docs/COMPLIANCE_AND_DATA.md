# Bullion — Compliance and Data

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23 |
| **Last updated** | 2027-01-02 (regulatory sources checked on 2026-12-23; see §11) |
| **Related** | [PROJECT_BRIEF](PROJECT_BRIEF.md) · [ARCHITECTURE §6](ARCHITECTURE.md#6-canonical-models-and-normalisation) · [MARKET_SIMULATION](MARKET_SIMULATION.md) · [OPEN_QUESTIONS](OPEN_QUESTIONS.md) |

> **Not legal advice.** This document records engineering intent and the author's current understanding. It makes no claim that any approach is lawful or compliant. Items marked **⚖ Review** require review by a qualified legal or licensing professional before they are relied upon, and always before any public release that uses real market data.

---

## 1. Position

- Bullion is a portfolio and educational paper-trading application. It is not a stock exchange, a stockbroker, a depository participant, an investment adviser, a research analyst or any other SEBI-registered intermediary, and it must not present itself as one.
- No real money is handled: there are no deposits, withdrawals, payments, real orders or real holdings.
- Bullion does not provide investment advice, recommendations, tips, targets or return projections. Features that could be read as advice (such as "buy signals" or model portfolios) are out of scope. ⚖ Review if such features are ever proposed.

## 2. Data categories

| # | Category | `source_type` | MVP source | Rule |
|---|---|---|---|---|
| 1 | Real company and listing information | `REAL_REFERENCE` | `local` instrument master | Use only where the source's terms permit; record the source in `reference_source`. |
| 2 | Real licensed historical market data | `REAL_HISTORICAL` | None in the MVP | Only under a licence that permits this use and display. |
| 3 | Real licensed live market data | `REAL_LIVE` | None in the MVP | Only under appropriate data rights, including redistribution to app users. |
| 4 | Synthetic historical data | `SYNTHETIC_HISTORICAL` | Bullion simulator | Always labelled as simulated. |
| 5 | Simulated live market data | `SIMULATED_LIVE` | Bullion simulator | Always labelled as simulated. |
| 6 | Simulated paper-trading execution | `PAPER_EXECUTION` | `paper` executor | Always labelled as simulated. |

**Strict separation (Confirmed, OQ-075).** Simulated and real market data are never combined or presented as equivalent. A central data-mode policy enforces this: the system refuses to start on a mixed configuration, whichever providers are configured ([ARCHITECTURE.md §7.5](ARCHITECTURE.md#75-data-mode-policy)). The initial release is simulated.

### 2.1 Simulated-data disclosure requirements
1. **Payloads:** every market-data and execution payload carries `provenance` with `is_simulated` ([API_SPECIFICATION.md §4](API_SPECIFICATION.md#4-shared-schemas)).
2. **Persistent UI indicator:** a visible "Simulated data" marker on every screen that shows prices, charts, depth or P&L, and a stronger banner in demo mode.
3. **Simulated charges:** any charge schedule that has not been verified is marked `is_illustrative` in payloads and labelled in the UI (OQ-077).
4. **First-run disclosure:** shown and acknowledged on registration, stating that prices, charts, depth, indices and executions are simulated; that simulated prices of real company names do not reflect actual trading; that the app is not investment advice; and that no real money is involved.
5. **About screen:** data sources, attributions and the disclosure text (served from `GET /api/v1/meta/disclosures` so it can be updated without an app release).
6. **Screenshots and demo material:** portfolio screenshots, videos and README images must keep the "Simulated" indicators visible.
7. **Real names + simulated prices** is the main misrepresentation risk: a screenshot could be mistaken for real prices of a named company. Real companies are a confirmed choice (OQ-002), so items 2–6 are what reduces the risk. ⚖ Review.

## 3. Reference data (company and listing information)

- Planned content: legal and display names, NSE symbols, BSE scrip codes and IDs, ISINs, series, tick and lot sizes, sector classification.
- **Initial source (Confirmed, OQ-030):** official NSE and BSE reference files, used behind `InstrumentProvider`, **subject to their access and usage terms**. Those terms have **not** been reviewed yet; that happens in Phase 4, before any file is imported or committed. If they do not permit the intended use, the source must be reconsidered. ⚖ Review.
- Names, symbols, ISINs and listing identifiers must be verified against those files, and the source and retrieval date recorded. Compilations and sector classification schemes can carry their own terms, even where single identifiers do not.
- The repository is MIT-licensed. **The licence covers Bullion's own code and documentation, not third-party data.** A reference file may be committed only if its terms allow redistribution; otherwise a public repository holds import instructions instead.
- **Company logos are excluded** from the MVP: logos are trademarks and image rights vary (OQ-034).
- Company names and exchange names are used descriptively. There must be no implication of endorsement by, or affiliation with, any company, exchange or index provider.

## 4. Market-data licensing and redistribution

### 4.1 Principles
1. **Never assume** that a publicly reachable endpoint, a free tier or a broker API grants the right to store, display or redistribute data to other users.
2. **Broker API access is not a redistribution licence.** Broker APIs typically license data for the account holder's own use. Showing that data to other Bullion users is redistribution unless the agreement explicitly permits it. ⚖ Review.
3. **Exchanges license market data.** NSE and BSE license real-time, delayed and end-of-day data, usually through data-vending agreements. Displaying exchange-sourced data to the public generally requires an appropriate agreement, either direct or through a licensed vendor whose terms allow it. ⚖ Review before any real data is shown.
4. **SEBI restricts sharing of price data, separately from any licence.** SEBI's May 2024 circular names virtual-trading services as the concern it addresses. §4.2 sets out the rules. A vendor's permission does not remove this restriction.
5. **Per-user credentials don't change the analysis.** "Each user brings their own broker API key" moves the licence to the user but brings security, credential-custody and terms-of-service risks. It is not planned.
6. **News** integration is optional and subject to the provider's terms (attribution, caching, headline vs full-text rights).

### 4.2 SEBI rules on sharing price data

**Bullion's position: simulated prices are the initial strategy, and no exchange price data is used at any delay.** The rules below matter only if that is ever reconsidered.

| Circular | Issued | Applies from | Relevant content |
|---|---|---|---|
| [SEBI/HO/MRD/MRD-PoD-3/P/CIR/2024/56](https://www.sebi.gov.in/legal/circulars/may-2024/norms-for-sharing-of-real-time-price-data-to-third-parties_83572.html), *Norms for sharing of real time price data to third parties* | 24 May 2024 | "the 30th day of issuance" | Observes that apps and platforms offer virtual trading or fantasy games based on real-time share prices, some with monetary incentives. Exchanges, clearing corporations, depositories and registered intermediaries must not share real-time price data with third parties, except where required for the orderly functioning of the securities market or to meet regulatory requirements, and under an agreement. Originally allowed sharing for investor education and awareness with a **1-day** lag and no monetary incentive. |
| [SEBI/HO/MIRSD/MIRSD-PoD-1/P/CIR/2025/11](https://www.sebi.gov.in/legal/circulars/jan-2025/details-clarifications-on-provisions-related-to-association-of-persons-regulated-by-the-board-miis-and-their-agents-with-persons-engaged-in-prohibited-activities_91356.html), on association with persons engaged in prohibited activities | 29 January 2025 | Clarifies regulations in force since 29 August 2024 (FAQ 17) | About regulated entities' associations, not data licensing. FAQ 8 describes who counts as "engaged solely in education": originally, a person not using the preceding **three months'** price data to indicate future prices, advice or recommendations about a security. |
| [HO/47/17/12(11)2025-MRD-POD3/I/11107/2026](https://www.sebi.gov.in/sebi_data/attachdocs/may-2026/1778242522289.pdf), *Norms for sharing and usage of price data for educational purposes* | 8 May 2026 | **1 July 2026** | Replaces both lags with **30 days**, for sharing and for usage. Sharing for investor education still requires no monetary incentive to participants and a legal agreement, now with an audit trail of data use. NISM alone may receive data with a 1-day lag, for its simulation lab. |

What this means for Bullion:
- The circulars bind exchanges, depositories and registered intermediaries. Bullion is none of these, but they are the parties it would obtain exchange data from, directly or through a vendor or broker API.
- **Bullion does not claim to qualify for the education provision.** Whether a paper-trading app is an "investor education and awareness activity" is a legal question. Qualifying would also need an agreement with the data provider; being an educational project is not enough. The NISM exception does not extend to anyone else. ⚖ Review.
- Even if it did apply, data at least 30 days old could not support live quotes. It might support historical charts, subject to a licence. ⚖ Review.
- SEBI's current online copy of the January 2025 circular notes the FAQ 8 change as effective 8 May 2026, while the May 2026 circular says its provisions apply from 1 July 2026. Both dates have passed, so the difference does not affect Bullion now.
- Whether these provisions have since been changed again or carried into a master circular was not exhaustively checked. ⚖ Verify before relying on them.

### 4.3 Candidate providers (not approved)
These have been discussed previously as **candidates only**. None has been evaluated, and nothing here states that any of them is free, unrestricted, accurate or suitable for redistribution.

| Candidate | Possible role | Status |
|---|---|---|
| Upstox (developer API) | Instrument master, historical, live (broker API) | Not evaluated |
| ICICI Direct Breeze API | Historical, live (broker API) | Not evaluated |
| Alpha Vantage | Historical (global coverage; Indian coverage to verify) | Not evaluated |
| TejHQ | To be clarified | Not evaluated; role and offering unknown |
| NSE / BSE official data products | Licensed reference, EOD, delayed or real-time data | Not evaluated |

### 4.4 Provider evaluation checklist (required before an adapter is approved)
1. Current terms of service and data licence (date and version recorded).
2. Permitted use: personal, internal, display to third parties, redistribution, derived data, caching or storage duration.
3. Commercial versus non-commercial and portfolio-demo use.
4. Coverage: NSE/BSE, the 50-company universe, indices, intervals, history depth, depth levels.
5. Real-time versus delayed versus EOD, and the exact delay.
6. Quotas, rate limits, concurrency limits, cost and overage behaviour.
7. Attribution and display requirements.
8. Authentication model and credential custody (server-side only).
9. SLA, outage history, data-quality notes.
10. Regulatory constraints (§4.2).
11. Exit: data deletion obligations on termination.

The outcome is recorded as an ADR, plus a row in the table above.

## 5. Attribution
- Where a provider's terms require attribution, it is shown in the About screen and adjacent to the data where required, and it is exposed through `meta/disclosures`.
- The simulator is attributed as "Simulated by Bullion".
- Open-source licences of dependencies are listed in an in-app licences screen (generated at build time, from Phase 8).

## 6. Trademarks and branding
- "NSE", "BSE", index names such as "NIFTY" and "SENSEX", and company names and logos are trademarks of their respective owners. Bullion uses exchange names only to identify listings, and does not use real index names for simulated indices (OQ-005).
- **Bullion 50 and Bullion 30** are original simulated indices. Nothing may suggest that NSE, BSE or an index provider endorses, calculates or is affiliated with them. Using an official index name or its data later needs permission or a licence first. ⚖ Review.
- **To check before public release:** whether "Bullion" conflicts with an existing trademark, and whether index names containing it could be mistaken for a gold or silver index. No search has been done. ⚖ Review.
- Bullion's UI, name and visual identity must be original; it must not copy the branding, logos or proprietary designs of existing trading apps.

## 7. Secrets management
- **JWT signing key:** the Ed25519 private key exists only on the backend, in the secret store. It is never placed in the mobile app.
- Secrets (JWT signing keys, database credentials, future provider API keys) come from environment variables locally and from the hosting platform's secret store in deployment. They are never committed. `.env` files are git-ignored; a `.env.example` carries placeholders only. How the passwords of the database roles are handled is in [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles). `npm run auth:keys` makes keys for local development only.
- **The mobile app contains no secrets.** It holds only user tokens, in the platform secure store, and the backend base URL.
- Provider credentials live only on the backend and are used only by the adapter for that provider.
- The Android signing key is kept out of the repository and backed up; how is deferred (OQ-084).
- CI uses GitHub Actions encrypted secrets with least privilege; secret scanning (GitHub push protection or `gitleaks`) runs in CI.
- Key rotation: the server can accept an old public key for up to 24 hours beside the new one, so nobody has to log in again (Confirmed, [ADR-0010](adr/0010-security-policy.md#keys)).
- Logs and error reports must never contain passwords, tokens, API keys or full request bodies of auth endpoints.

## 8. Personal data and privacy

### 8.1 Data inventory (MVP)
| Data | Purpose | Retention |
|---|---|---|
| Email | Login, verification, password reset | Until account deletion |
| Password hash | Authentication | Until account deletion |
| IP addresses of requests without a sign-in, email addresses for which a wrong password was entered at a login or a deletion, and which network asked for or wrongly entered a reset code of which user, as fingerprints in memory only | Rate limits ([ADR-0010](adr/0010-security-policy.md#rate-limits-and-failed-logins)) | Removed by a later request once they no longer count: after at most 15 minutes, for reset codes after 24 hours. Otherwise when the server stops. |
| Consent record (notice version, time) and the 18+ declaration | Evidence of consent and of the declaration (Confirmed, P3-D10, OQ-044) | Until account deletion, unless legal review finds it must be kept (§8.4). ⚖ Review |
| Display name (optional) | UI | Until account deletion |
| Sessions (time of login and of last use, when and why one ended), refresh token hashes, optional device label | Session management across devices | Sessions: until 7 days after they expired, also if they ended earlier, so at most 37 days after the last use. Used refresh token hashes: until 30 days after their use. Or until account deletion. Met since M7 of Phase 3 (see below). |
| Email verification and reset codes (hashed), with the times when they were made and ended; times of wrong attempts; when the address was verified | Verification, password reset, limits on guessing and on emails | Codes: until 7 days after they expired, also if they were used earlier. Attempts: until 7 days after they were made. Or until account deletion. Time of verification: until account deletion. Met since M7 of Phase 3 (see below). |
| Paper orders, trades, ledger, holdings (archived portfolios included), watchlists | Core features | Until account deletion, then deleted. A portfolio reset moves past records to the read-only Portfolio History; it does not delete them. |
| Audit log (minimal metadata) | Security | Period subject to legal review (§8.4). Nothing removes an entry yet. On account deletion, the IDs of the user, the session and the request are cleared. When an old session is removed, only its own ID is cleared. ⚖ Review |
| Application logs (no personal data by design) | Operations | Proposed 30 days, valid only if they really contain no personal data and no logging obligation applies (§8.2). ⚖ Review |

**Old records are removed about once an hour while the server runs** ([ADR-0010](adr/0010-security-policy.md#removing-old-records)). If it is switched off or cannot reach the database, they stay longer. Accounts that were never verified are not removed (OQ-108).

Not collected: phone number, PAN, Aadhaar, address, bank details, KYC data, precise location, contacts, device identifiers, advertising IDs. The optional device label is a name for the user's own session list, not an identifier. There is no third-party analytics or advertising SDK in the MVP (Proposed); adding any requires an ADR and a privacy review. The email delivery service (not chosen, OQ-085) will process email addresses on Bullion's behalf, and the hosting provider will store all of this data; both must be named in the privacy notice. ⚖ Review.

### 8.2 DPDP Act, 2023 and DPDP Rules, 2025

**Notification is not commencement.** The Act and Rules were published before most of their obligations take effect.

| Instrument | Published | In force |
|---|---|---|
| [Digital Personal Data Protection Act, 2023 (No. 22 of 2023)](https://www.meity.gov.in/static/uploads/2024/06/2bf1f0e9f04e6fb4f8fef35e82c42aa5.pdf) | August 2023 | Section 1(2): on dates the government notifies, which may differ by provision. The commencement notification is reported as G.S.R. 843(E) of 13 November 2025. **To verify:** only secondary sources were found for its section-by-section dates. |
| [Digital Personal Data Protection Rules, 2025, G.S.R. 846(E)](https://www.meity.gov.in/static/uploads/2025/11/53450e6e5dc0bfa85ebd78686cadad39.pdf) | Gazette dated 13 November 2025 | Set by Rule 1, below |

| Rules | In force | Date | Content relevant here |
|---|---|---|---|
| 1, 2, 17–21 | On publication | November 2025 | Definitions; the Data Protection Board |
| 4 | One year after publication | November 2026 | Consent Managers (not relevant to Bullion) |
| 3, 5–16, 22, 23 | Eighteen months after publication | **May 2027** | Notice, security safeguards, breach intimation, retention, contact details, children, data principals' rights |

The exact day is the 13th or 14th of the month: the gazette is dated 13 November 2025, while its e-gazette identifier and the [government's press note](https://www.pib.gov.in/PressReleasePage.aspx?PRID=2190655) indicate 14 November. **To verify:** secondary sources report a 2026 proposal to shorten the eighteen months; no notified amendment was found.

As of this document's date, the main obligations are therefore published but not yet in force. Bullion could be public when they are, so they are treated as design inputs now. ⚖ Review whether and how they apply to a non-commercial portfolio project.

| Topic | Provision | Design response |
|---|---|---|
| Notice and consent | Rule 3: standalone, plain-language notice itemising the data and purposes, with links to withdraw consent, exercise rights and complain to the Board | Privacy notice at registration; consent stored with time and notice version |
| Purpose limitation, minimisation | Act | Data inventory in §8.1 |
| Rights | Act, Chapter III: access, correction, erasure, grievance redressal. Rule 14: grievance responses within at most 90 days | View and export (from Phase 9), edit display name, `DELETE /api/v1/me`, published contact |
| Security safeguards | Rule 6: including access control, logging, backups, and keeping the logs and personal data needed to detect and investigate unauthorised access **for one year** | [ARCHITECTURE.md §14](ARCHITECTURE.md#14-security); log retention subject to review (§8.4) |
| Breach intimation | Rule 7: affected users and the Board without delay; detailed report to the Board within 72 hours | Documented incident process before public release |
| Retention | Rule 8(3): personal data, associated traffic data and processing logs kept **at least one year** from processing, for the purposes in the Seventh Schedule, then erased. An illustration applies this even where a user deletes their account. | Whether this applies to Bullion is **not established**. No blanket one-year retention is assumed (§8.4). ⚖ Review |
| Children | Act: a child is anyone under 18; verifiable parental consent is required | 18+ only, with an explicit self-declaration at registration and no date of birth (Confirmed, OQ-044). ⚖ Review whether self-declaration is enough: mandatory before a public release. |

**Outstanding before any public release (Confirmed 2026-12-27).** None of this has been done. Development may continue meanwhile, but no build may be given to the public.
- Legal review (OQ-042), including the 18+ self-declaration, the consent record and the retention obligations.
- A final privacy notice. Until then, registration records the version of a **draft** notice, [`draft-4`](PRIVACY_NOTICE_DRAFT.md), which has not been legally reviewed and is not suitable for a public release.
- A decision on what registration reveals (OQ-107): anyone can find out whether an email address is registered.
- Decisions on the two gaps of the security policy (OQ-105), accounts that were never verified (OQ-108), the remaining way to block a password reset (OQ-109), an email after a changed password (OQ-110), deleting an account without being able to sign in (OQ-111), and the number of emails to one address (OQ-112, also before any real email service).

### 8.3 Other considerations (⚖ Review)
- IT Act, 2000 and associated rules on reasonable security practices.
- CERT-In directions (2022) on incident reporting and log retention. **To verify:** the official text could not be retrieved for this review, so no period is quoted. Applicability to a portfolio service is also to be confirmed.
- **Android distribution:** the app is distributed as a direct APK download, so Google Play policies do not apply initially. They would need review if a Play listing were ever planned. Android's developer verification rules do affect direct APKs ([ARCHITECTURE.md §18.1](ARCHITECTURE.md#181-installing-and-updating-the-apk)).
- Publishing an APK is a public release even without an app store. Disclosures, the privacy notice and the review in OQ-042 apply just the same.

### 8.4 Account deletion

**Confirmed (OQ-041):** deleting an account permanently deletes the user's portfolios, orders, trades, holdings, virtual cash ledger, watchlists, sessions and other associated data. The mechanism, and how this differs from a portfolio reset, are in [DATABASE_DESIGN.md §4.8](DATABASE_DESIGN.md#48-portfolio-reset-and-account-deletion).

**As built in M7 of Phase 3.** `DELETE /me` removes the user with everything that belongs to them in one transaction, at once and for good. The database keeps only the entries of the audit log, without identity: each has an ID of its own, the action and the time. One more entry says that an account was deleted.

**What a deletion does not reach**

| Place | What remains |
|---|---|
| Request log of the server | Request ID, route, status and time, but no user. The times can match those of entries in the audit log, and a client may have chosen a request ID that says something about the user. |
| Files of PostgreSQL | Deleted rows, until their space is used again |
| Memory of the rate limiter | Fingerprints, until they are removed as described in §8.1 |
| Files of the development email adapter (`dev-mail/`) | Address and code, until somebody deletes them |
| Backups | None exist today |
| A later proxy, hosting provider (OQ-083) or email service (OQ-085) | Whatever they record; to be settled when they are chosen |

**Exceptions** are limited to records that a legal or security obligation independently requires.

- **M7 keeps nothing of a user beyond what is listed above, and no exception is assumed.** Whether the law requires keeping certain records, or deleting more, is **not settled** (OQ-042). In particular, trading records are not all kept for one year by default.
- The provisions that might require something are DPDP Rules 6(1)(e) and 8(3) and the CERT-In directions (§8.2, §8.3). Whether they apply to a non-commercial paper-trading project, from when, and to which records, needs **applicability verification and legal review** before public release (OQ-042). ⚖ Review.
- If one does apply, only the records it covers are kept, for only the period it requires, apart from product data and with access restricted. This section then lists them, and the privacy notice says so.
- Copies in backups remain until those backups expire. The privacy notice states that period.

## 9. Data retention for market data
- Synthetic and simulated data has no licensing retention limits; retention is an engineering choice ([DATABASE_DESIGN.md §4.6](DATABASE_DESIGN.md#46-market-data-module)).
- For any future licensed data: storage duration, caching and deletion-on-termination follow the licence, enforced per provider (for example by `provider_code` on stored rows).

## 10. If Bullion ever expands beyond paper trading
Any of the following changes Bullion's regulatory character fundamentally. Each requires legal review and is **not** planned:

| Expansion | Likely considerations (⚖ Review) |
|---|---|
| Real order placement through a broker's API | Broker agreement and API terms; SEBI's circular of 4 February 2025 on [safer participation of retail investors in algorithmic trading](https://www.sebi.gov.in/sebi_data/attachdocs/feb-2025/1738665456458.pdf), whose implementation timeline was [later extended](https://www.sebi.gov.in/sebi_data/attachdocs/sep-2025/1759232056254.pdf) (current status to verify); order audit trails; credential custody; separation from paper accounts ([ARCHITECTURE.md §5.5](ARCHITECTURE.md#55-accountprovider)). |
| Acting as a broker | SEBI stockbroker registration, exchange membership, KYC/AML (PMLA), capital and audit requirements: far outside project scope. |
| Real live or delayed market data | §4 in full, including exchange licensing and SEBI's price-data rules (§4.2). |
| Advice, tips, research or model portfolios | SEBI (Investment Advisers) and (Research Analysts) Regulations; restrictions concerning unregistered financial influencers. |
| Monetisation (ads, subscriptions, contests with prizes) | Changes licensing terms (commercial use), consumer protection, and potentially gaming or prize-competition rules. |
| Handling real users' financial or KYC data | Elevated DPDP obligations, possibly sectoral rules; security certification. |

Paper and real contexts must remain technically separate: distinct account kinds, tables and services. The MVP schema forbids non-paper accounts ([DATABASE_DESIGN.md §4.4](DATABASE_DESIGN.md#44-accounts-module)).

## 11. Source verification record

Checked on 2026-12-23. "Read" means the official document itself was opened, not a summary.

| Source | Result |
|---|---|
| SEBI circular, 24 May 2024 | Read (sebi.gov.in) |
| SEBI circular, 29 January 2025, in the version updated 8 May 2026 | Read (sebi.gov.in) |
| SEBI circular, 8 May 2026 | Read (sebi.gov.in) |
| SEBI retail algorithmic-trading circular, 4 February 2025 | Issue date, number and subject confirmed (sebi.gov.in); content not reviewed in detail |
| DPDP Act, 2023 | Sections cited here read (meity.gov.in) |
| DPDP Rules, 2025, G.S.R. 846(E) | Rules cited here read in the English text; commencement clause and gazette date confirmed in the MeitY copy |
| G.S.R. 843(E), commencement of the Act | **Not verified** against an official copy |
| Reported proposal to shorten the DPDP timeline | **Not verified**; secondary sources only |
| CERT-In directions, 2022 | **Not verified**; official site unreachable |
| Google's Android developer verification help page | Read (support.google.com); says global expansion in 2027, with no date for India |
| NSE/BSE reference-file terms, NSE/BSE data-vending terms, Google Play policies, provider terms, trademark ownership | **Not reviewed** |

Regulations change. Repeat this check before Phase 10 and before any decision to use real market data.

# Bullion — Database Design

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23. Confirmed requirements: security/ISIN holdings (OQ-015), charges (OQ-021), integer-paise storage (OQ-079), portfolio reset (OQ-018), account deletion (OQ-041), sessions (OQ-011), email codes (OQ-086) and access to archived portfolios (OQ-087). The table designs that implement them, and everything else here, are **Proposed**. Migrations are written in Phase 3 onwards; `market_data_mode` exists since M1 of Phase 3; `users` (only its key), `accounts`, `portfolios` and `cash_ledger_entries` since M2. Where a table exists, its migration is authoritative. Confirmed on 2026-12-27 for Phase 3: OQ-019, OQ-065, OQ-098 and P3-D1 to P3-D11; and for watchlists, OQ-099 and OQ-103. |
| **Last updated** | 2027-01-02 |
| **Related** | [ADR-0003](adr/0003-postgresql-database.md) · [ARCHITECTURE §11](ARCHITECTURE.md#11-concurrency-and-transactional-integrity) · [API_SPECIFICATION](API_SPECIFICATION.md) · [MARKET_SIMULATION](MARKET_SIMULATION.md) |

The column lists below are design specifications, not migration code.

---

## 1. Design principles

1. **Company ≠ security ≠ listing.** `companies` holds issuers, `securities` holds share classes identified by ISIN, and `instruments` holds exchange listings of securities (and indices). See §3.1. Identity never depends on a provider.
2. **Provider identifiers are mappings.** Vendor symbols, tokens and codes live only in `provider_instrument_mappings`.
3. **Integer paise.** Every monetary amount and share price is stored as a whole number of paise in a `BIGINT` whose name ends in `_paise` (§2). No floating point anywhere in financial paths.
4. **Ledger first.** Cash changes only through append-only `cash_ledger_entries`; `portfolios.cash_balance_paise` is a locked, constrained projection.
5. **Constraints as defence in depth.** Invariants that the application enforces are also enforced by `CHECK`, `UNIQUE` and `FOREIGN KEY` constraints.
6. **UTC everywhere.** All timestamps are `timestamptz`, written in UTC. Business dates that are inherently local (trading dates, holidays) are `date` values interpreted in `Asia/Kolkata`.
7. **Minimal.** No tables for out-of-scope features. No partitioning, TimescaleDB or event store initially.
8. **Module ownership.** Each table belongs to one monolith module ([ADR-0004](adr/0004-modular-monolith.md)). Cross-module foreign keys are allowed (one database), but writes go through the owning module's services.

## 2. Financial value representation

Decision record: [ADR-0005](adr/0005-integer-paise.md). Integer-paise storage is **Confirmed** (OQ-079); the precision and rounding rules below are the definitions that decision asked for.

### 2.1 What is stored how

| Kind | Stored as | In Rust | Notes |
|---|---|---|---|
| Monetary amounts: cash, trade value, charges, cost basis, P&L | `BIGINT`, whole paise | `Money` wrapping `i64` | ₹10,00,000 is `100000000` |
| Share prices: fills, limits, bid/ask, tick size | `BIGINT`, whole paise per share | `Price` wrapping `i64` | A tick of ₹0.05 is `5`. Exact as long as every tick is a whole number of paise, which the instrument sync validates. |
| Index values | `BIGINT`, hundredths of a point | `IndexValue` wrapping `i64` | Index points are not money and are never added to it. |
| Average cost | **Not stored.** Derived as cost basis ÷ quantity | `Decimal`, output only | Shown in rupees at 4 dp |
| Charge rates, index weights | `NUMERIC(10,8)` | `Decimal` | Fractions, not percentages |
| Index base price | `NUMERIC(18,6)`, in paise | `Decimal` | A scaling reference that may be fractional after a primary-listing change |
| Percentages | Not stored | `Decimal`, output only | 2 dp |
| Quantity, volume | `BIGINT` | `Quantity` wrapping `i64` | Whole shares, zero or more. An order needs at least one. |

`BIGINT` paise reaches about ₹9.2 × 10¹⁶, far beyond any virtual portfolio.

### 2.2 Alternatives

| Option | Verdict |
|---|---|
| Integer paise for amounts, `Decimal` for rates and ratios | **Confirmed.** Amounts are exact by construction; a fraction of a paisa cannot be stored by accident. |
| `NUMERIC(18,2)` for amounts | Previously proposed; replaced. Also exact, but a wrong scale can be rounded silently on insert. |
| `f64` / `DOUBLE PRECISION` | **Forbidden** for stored amounts and for every calculation on them. The simulator's internal state may use it, because it is not an amount (Confirmed, OQ-088); prices leave the simulator as whole paise. |

### 2.3 Rounding rules

Rounding happens only at the points listed here. Everywhere else, amounts are integers that are added, subtracted or multiplied by a whole quantity, which is exact.

| Calculation | Rule |
|---|---|
| Trade value = price × quantity | Exact integer product; no rounding |
| Each charge component = base × rate | The rate is a `Decimal`; the product is computed exactly in integers and rounded **once** to whole paise, half-up (Proposed; confirmed with the rates, OQ-077). The total is the sum of the rounded components. |
| Cost basis or purchase charges released by a sale = pool × quantity sold ÷ quantity held | 128-bit integer arithmetic, rounded once to whole paise, half-even. Selling the whole holding releases the whole pool, so nothing is left behind. |
| Simulated price | Rounded to the instrument's tick, giving whole paise, before it leaves the simulator |
| Index value | Computed as `Decimal`, rounded to hundredths of a point, half-even |
| Average cost (4 dp), percentages (2 dp) | Rounded half-even for output only; never fed back into a calculation |

**Preventing silent errors**
- `Money` and `Price` are separate types. They cannot be built from a float, mixed with each other or with an index value, or combined with a `Decimal` without naming a rounding mode.
- All arithmetic is overflow-checked. An order whose value would overflow is rejected during validation; no amount ever wraps or saturates.
- What a sale releases is subtracted from the pool, and the remainder is never recalculated. Released and remaining parts therefore always add up to the original.
- Database `CHECK`s and the invariants in §6 catch any remaining mistake inside the transaction.
- `SUM()` over `BIGINT` returns `NUMERIC` in PostgreSQL. The result is converted back with a range check, never through a float.

### 2.4 At the API boundary

Paise are an internal unit. **Users always see rupees** (Confirmed, OQ-088).

JSON carries rupee amounts as **decimal strings** such as `"2450.05"` (Confirmed, OQ-065; [API_SPECIFICATION.md §3.3](API_SPECIFICATION.md#33-data-formats)). Converting between whole paise and a 2 dp string moves the decimal point and nothing else, so it is exact in both directions. Input with more than two decimal places is rejected, not rounded. Formulas and a worked example are in [API_SPECIFICATION.md §5.8](API_SPECIFICATION.md#58-holdings-and-portfolio).

## 3. Identifiers and conventions

- Primary keys are `uuid`, **UUIDv7** generated by the application through the `IdGenerator` port (Confirmed, OQ-064). They are time-ordered (good B-tree locality) and non-enumerable. Exception: `exchanges` uses its natural code.
- Column names are `snake_case`; tables are plural.
- One migration per topic, named `NNNN_what_it_adds.sql`. It grants `bullion_app` the rights to each new table by name (§7).
- Enumerations are `text` + `CHECK (col IN (…))` rather than PostgreSQL `ENUM` types, which are awkward to evolve in migrations.
- Every mutable table has `created_at`; append-only tables have only that. `updated_at` is added to a table when something reads it (M2-3).
- Times have whole microseconds, as in PostgreSQL. The `Clock` adapter cuts off the rest, so a stored time equals the one in memory (M2-7).
- Money columns are `BIGINT`, hold paise and end in `_paise`.
- Soft delete is not used. Portfolio reset archives; account deletion deletes (§4.8).

### 3.1 Company, security, listing, instrument (Confirmed, OQ-015)

| Concept | What it is | Stored as | Example (placeholder data) |
|---|---|---|---|
| **Company** | The underlying business. | `companies` | Example Industries Ltd |
| **Security** | One share class of a company, identified by its ISIN. **The unit of ownership.** | `securities` | Example Industries ordinary shares, ISIN `INE000A01010` |
| **Listing** | The fact that a security is listed on an exchange. **The unit of trading.** | An `EQUITY` row in `instruments` | Those shares on NSE; the same shares on BSE |
| **Instrument** | Bullion's internal record, with its own UUID, for anything that can be quoted: a listing or an index. | `instruments` | Two `EQUITY` rows above, plus an `INDEX` row |

A company has one or more securities; a security has one or more listings. Listings are not a separate table: every listing is exactly one `EQUITY` instrument, and an index is the only instrument that is not a listing.

Consequences:
- A user **trades an instrument** and **owns a security**. Buying on NSE and selling the same ISIN on BSE uses one holding.
- Two share classes of the same company have different ISINs, so they are two securities and two holdings. They are never merged.
- Orders and trades keep `instrument_id`, so the execution exchange is never lost.

## 4. Tables

### 4.1 Identity module

**`users`**

**As built in M4 (M4-5, `0004_registration.sql`):** all columns below except `status`, `updated_at` and `last_login_at`, which nothing uses yet. The server may insert, and read only the columns that `/me` needs and, since M5, the password hash for a login. Since M6 it may change `email_verified_at` and `password_hash`, nothing else ([ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles)).

| Column | Type | Constraints / notes |
|---|---|---|
| `id` | `uuid` | PK |
| `email` | `text` | NOT NULL; stored as entered; uniqueness on `lower(email)`. ASCII only, at most 254 bytes, so `lower(email)` equals the comparison value of `domain` ([ADR-0010](adr/0010-security-policy.md#email-addresses)) |
| `email_verified_at` | `timestamptz` | NULL until verified; orders are refused while it is NULL |
| `password_hash` | `text` | NOT NULL; Argon2id PHC string |
| `display_name` | `text` | NULL; optional; 1 to 50 characters |
| `adult_declared_at` | `timestamptz` | NOT NULL; when the user declared to be 18 or older |
| `notice_version` | `text` | NOT NULL; the accepted notice, 1 to 40 characters |
| `notice_accepted_at` | `timestamptz` | NOT NULL |
| `status` | `text` | `ACTIVE` \| `DISABLED` |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL |
| `last_login_at` | `timestamptz` | NULL |

Indexes: `UNIQUE (lower(email))`. Account deletion deletes this row (§4.8). A user may be signed in on several devices at once; nothing here ties an account to a device.

**Declaration and notice (Confirmed: OQ-044, P3-D10).** Registration stores that the user declared to be 18 or older, the version of the accepted notice, and the time of acceptance. No date of birth is stored. They are columns of `users` (M4-5). Account deletion removes them, unless legal review requires otherwise (§4.8).

**`auth_sessions`** (one row per login, so one per device)

**As built in M5 (M5-7, `0005_sessions.sql`):** all columns below; the reason `PASSWORD_RESET` since M6. The server may insert, extend and end a session, but not delete it itself. Sessions of M4 stay valid; their `last_used_at` is the time of the registration.

| Column | Type | Constraints / notes |
|---|---|---|
| `id` | `uuid` | PK; carried in the access token as `sid` |
| `user_id` | `uuid` | FK → `users.id` ON DELETE CASCADE |
| `device_label` | `text` | NULL; 1 to 50 characters; optional name shown in the session list, such as a phone model. Never used for a decision. |
| `created_at`, `last_used_at` | `timestamptz` | NOT NULL; `last_used_at` is the login or the last refresh |
| `expires_at` | `timestamptz` | NOT NULL; after `last_used_at`; login time + 30 days, moved to now + 30 days in the same transaction as each successful refresh (sliding) |
| `revoked_at` | `timestamptz` | NULL; set together with the reason |
| `revoke_reason` | `text` | NULL \| `LOGOUT` \| `USER_REVOKED` \| `PASSWORD_RESET` \| `TOKEN_REUSE` |

Indexes: `(user_id)`; since M7, `(expires_at)` for the removal of old sessions, and `UNIQUE (id, user_id)`, to which `audit_log` refers (§4.7).

**`refresh_tokens`** (each rotation within a session)

**As built in M5:** all columns below, with a second index on `session_id`, and since M7 one on `used_at` where it is set. The server may insert a token and mark it as used, nothing else.

| Column | Type | Constraints / notes |
|---|---|---|
| `id` | `uuid` | PK |
| `session_id` | `uuid` | FK → `auth_sessions.id` ON DELETE CASCADE |
| `token_hash` | `bytea` | NOT NULL UNIQUE; SHA-256 of the token |
| `issued_at` | `timestamptz` | NOT NULL; a live token expires with its session |
| `used_at` | `timestamptz` | NULL until rotated. A token presented again after this is **reuse**, and the session is revoked. |

`UNIQUE (session_id) WHERE used_at IS NULL`: one live token per session. Rotation locks the session row, so two simultaneous refreshes cannot both succeed. A refresh that fails does not extend the session. Used tokens are kept for 30 days so that reuse can be recognised; an older one is simply unknown and rejected.

**`email_codes`** (six-digit, single-use codes; Confirmed for email verification, OQ-086. Limits are in [ARCHITECTURE.md §9.2](ARCHITECTURE.md#92-email-codes))

**As built in M6 (M6-4, `0006_email_codes.sql`):** all columns below. One row is one email, so the sending limits count rows. The server may insert and read a code and end it, but not delete it itself or change when it was made.

| Column | Type | Constraints / notes |
|---|---|---|
| `id` | `uuid` | PK |
| `user_id` | `uuid` | FK → `users.id` ON DELETE CASCADE |
| `purpose` | `text` | NOT NULL; `VERIFY_EMAIL` \| `RESET_PASSWORD` |
| `code_hash` | `bytea` | NOT NULL; 32 bytes; HMAC of user, purpose and code with a server secret, because six digits could be guessed from a plain hash |
| `created_at` | `timestamptz` | NOT NULL; used for the resend cooldown and the hourly and daily limits. A code expires 10 minutes later; `domain` decides this, so no column stores it. |
| `ended_at` | `timestamptz` | NULL; when the code was used or replaced by a newer one |

`UNIQUE (user_id, purpose) WHERE ended_at IS NULL`: at most one live code for each purpose. Issuing a new one ends the one before in the same transaction. Index: `(user_id, created_at)`.

**`wrong_email_codes`** (one row for each wrong attempt; rules Confirmed, OQ-100; as built in M6)

| Column | Type | Constraints / notes |
|---|---|---|
| `id` | `uuid` | PK |
| `user_id` | `uuid` | FK → `users.id` ON DELETE CASCADE |
| `purpose` | `text` | NOT NULL; as above |
| `attempted_at` | `timestamptz` | NOT NULL |

Attempts belong to the user and the purpose, not to a code: a counter in `email_codes` would be reset by a new code. They are read and written with the row of the user locked, and committed even though the request fails. The server may insert and read them, but neither change nor delete one itself. Index: `(user_id, purpose, attempted_at)`. How often one network may use up the attempts of a user is counted in memory, not here ([ADR-0010](adr/0010-security-policy.md#blocking-the-reset-of-another-user)).

**Removing old records (Confirmed 2026-12-31, M7-7, M7-8, M7-10, M7-11; as built in M7, `0007_deletion_and_cleanup.sql`).** The running server calls four functions, in this order, about once an hour. They have no parameters: PostgreSQL's clock alone decides, and each call removes at most 500 rows and skips locked ones.

| | Function | Removes |
|---|---|---|
| 1 | `clean_up_refresh_tokens()` | Tokens used more than 30 days ago |
| 2 | `clean_up_sessions()` | Sessions that expired more than 7 days ago and have no used token left, each with its live token. One that was ended early stays as long as if it had not been. |
| 3 | `clean_up_email_codes()` | Codes made more than 7 days and 10 minutes ago, which is 7 days after they expired, used or not |
| 4 | `clean_up_wrong_email_codes()` | Attempts made more than 7 days ago |

The periods are also in `domain/src/security/policy.rs`; a test compares both. The schedule and the effects of a wrong clock are in [ADR-0010](adr/0010-security-policy.md#removing-old-records) and [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#functions). Unverified accounts are not removed (OQ-108), nor is any entry of `audit_log`. No IP address or device fingerprint is stored (data minimisation).

### 4.2 Reference-data module

**`exchanges`**

| Column | Type | Notes |
|---|---|---|
| `code` | `text` | PK: `NSE`, `BSE` |
| `name` | `text` | NOT NULL |
| `mic` | `text` | ISO 10383 MIC (`XNSE`, `XBOM`) |
| `timezone` | `text` | `Asia/Kolkata` |

**`companies`**

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `legal_name` | `text` | NOT NULL |
| `display_name` | `text` | NOT NULL |
| `sector`, `industry` | `text` | NULL |
| `reference_source` | `text` | NOT NULL; provenance of the reference data |
| `created_at`, `updated_at` | `timestamptz` | |

**`securities`** (one row per ISIN)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `company_id` | `uuid` | NOT NULL; FK → `companies.id` |
| `isin` | `text` | NOT NULL; `UNIQUE`; `CHECK (isin ~ '^IN[A-Z0-9]{9}[0-9]$')` |
| `display_name` | `text` | NOT NULL; distinguishes share classes |
| `security_type` | `text` | `EQUITY_SHARE` in the MVP |
| `reference_source` | `text` | NOT NULL |
| `created_at`, `updated_at` | `timestamptz` | |

Index: `(company_id)`. An issuer can be assigned a new ISIN after some corporate actions. Corporate actions are out of scope (OQ-028), so the MVP treats an ISIN as fixed.

**`instruments`** (one row per exchange listing, or per index)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `instrument_type` | `text` | `EQUITY` \| `INDEX` |
| `security_id` | `uuid` | FK → `securities.id`; `CHECK ((instrument_type = 'EQUITY') = (security_id IS NOT NULL))` |
| `exchange_code` | `text` | FK → `exchanges.code`; `CHECK (instrument_type = 'INDEX' OR exchange_code IS NOT NULL)`; NULL for Bullion's own simulated indices |
| `symbol` | `text` | NOT NULL; exchange trading symbol, such as the NSE symbol or BSE scrip ID |
| `exchange_security_code` | `text` | NULL; for example a BSE numeric scrip code (exchange-assigned, not vendor-assigned) |
| `series` | `text` | NULL; for example `EQ` |
| `display_name` | `text` | NOT NULL |
| `tick_size_paise` | `BIGINT` | `> 0`; required for `EQUITY` |
| `lot_size` | `BIGINT` | NOT NULL DEFAULT 1, `> 0` |
| `is_primary` | `boolean` | NOT NULL DEFAULT false; the listing used for valuation and indices (§4.2.1); `CHECK (NOT is_primary OR instrument_type = 'EQUITY')` |
| `is_tradable` | `boolean` | NOT NULL; `CHECK (instrument_type = 'EQUITY' OR is_tradable = false)` |
| `status` | `text` | `ACTIVE` \| `SUSPENDED` \| `DELISTED` |
| `created_at`, `updated_at` | `timestamptz` | |

Constraints and indexes:
- `UNIQUE (exchange_code, symbol)`; `UNIQUE (symbol) WHERE exchange_code IS NULL`.
- `UNIQUE (security_id, exchange_code) WHERE instrument_type = 'EQUITY'`: one listing per security per exchange. A change of series updates the row.
- `UNIQUE (security_id) WHERE is_primary`: at most one primary listing per security.
- `UNIQUE (id, security_id)`: redundant for uniqueness, but the target of the composite foreign keys that stop a trade from naming a listing of a different security.
- ISIN and company are not repeated here; they come from `securities`.
- Search over symbol, name and ISIN may use a trigram or prefix index (`pg_trgm` is a standard contrib extension; with only ~100 rows a sequential scan is fine, so the index is optional, OQ-074).

#### 4.2.1 Primary-listing policy (Confirmed, OQ-081)

Every security with at least one `ACTIVE` listing has exactly one primary listing. The instrument sync job sets it:

1. The `ACTIVE` NSE listing, if there is one.
2. Otherwise the `ACTIVE` BSE listing.

This decides valuation and index prices only. When placing an order, the user chooses any exchange on which the security is listed.

A BSE-only security therefore has its BSE listing as primary and is valued and indexed like any other. The primary changes only when the sync job runs, and takes effect at the next session. A stale or missing price **never** causes a switch, because NSE and BSE prices differ slightly and switching would create false price moves. Stale and missing prices are handled in [MARKET_SIMULATION.md §7.3](MARKET_SIMULATION.md#73-indices).

**`index_constituents`** (used to compute simulated indices)

| Column | Type | Notes |
|---|---|---|
| `index_instrument_id` | `uuid` | FK → `instruments.id` (must be `INDEX`; checked by the application) |
| `security_id` | `uuid` | FK → `securities.id` |
| `price_instrument_id` | `uuid` | The listing supplying the price: the security's primary listing; composite FK `(price_instrument_id, security_id)` → `instruments (id, security_id)` |
| `weight` | `NUMERIC(10,8)` | `> 0`; weights per index sum to 1 (checked by the application) |
| `base_price` | `NUMERIC(18,6)` | `> 0`; price in paise of `price_instrument_id` at the index base date, rescaled if the primary listing changes |
| PK | | `(index_instrument_id, security_id)` |

**`provider_instrument_mappings`**

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `instrument_id` | `uuid` | FK → `instruments.id` |
| `provider_code` | `text` | NOT NULL, for example `bullion-simulator`, `local`, `vendorx` |
| `provider_instrument_key` | `text` | NOT NULL; the vendor's token or ID |
| `provider_symbol` | `text` | NULL; the vendor's display symbol |
| `provider_metadata` | `jsonb` | NULL; vendor extras, never read by the domain |
| `valid_from` | `timestamptz` | NOT NULL |
| `valid_to` | `timestamptz` | NULL = current |

Indexes: `UNIQUE (provider_code, provider_instrument_key) WHERE valid_to IS NULL`; `UNIQUE (instrument_id, provider_code) WHERE valid_to IS NULL`. Validity ranges keep history when a vendor reassigns keys.

**`market_holidays`**

| Column | Type | Notes |
|---|---|---|
| `exchange_code` | `text` | FK → `exchanges.code` |
| `trading_date` | `date` | IST date |
| `description` | `text` | |
| `source` | `text` | NOT NULL; the official exchange notice the entry came from |
| PK | | `(exchange_code, trading_date)` |

**`calendar_years`**: `exchange_code text FK`, `year int`, `source text NOT NULL`, `verified_at timestamptz NOT NULL`, PK `(exchange_code, year)`. It records that a year's holiday list has been checked against the exchange's official calendar. Without it, a missing list would look the same as a year with no holidays, and the market would open on days it should not ([MARKET_SIMULATION.md §9.1](MARKET_SIMULATION.md#91-market-clock)).

Session times (09:15–15:30 IST and so on) are configuration, not table data, in the MVP ([MARKET_SIMULATION.md §9](MARKET_SIMULATION.md)).

### 4.3 Watchlists module

**`watchlists`**: `id uuid PK`, `user_id uuid FK → users ON DELETE CASCADE`, `name text NOT NULL CHECK (length(name) BETWEEN 1 AND 40)`, `position int NOT NULL`, `is_default boolean NOT NULL`, timestamps. `UNIQUE (user_id, lower(name))`; `UNIQUE (user_id) WHERE is_default`: at most one default per user. `UNIQUE (user_id, position)`, checked at the commit so that lists can change places: the display order is never ambiguous.

**`watchlist_items`**: `watchlist_id uuid FK → watchlists ON DELETE CASCADE`, `instrument_id uuid NOT NULL` (the selected listing), `security_id uuid NOT NULL` (its security), `position int NOT NULL`, `added_at timestamptz`. PK `(watchlist_id, security_id)`. Composite FK `(instrument_id, security_id)` → `instruments (id, security_id)`. Created in Phase 7.

The limits of 10 lists and 50 entries (Confirmed, OQ-019) are enforced in the application, inside a transaction that locks the parent row. Registration creates one list named `Watchlist`. Deleting a list deletes its entries, never a security or a holding.

**Entries (Confirmed, OQ-099).** An entry keeps the listing that the user selected, on NSE or BSE, and the security it belongs to.
- The primary key allows a security only once per list, whichever listing was selected. Other lists may contain it too.
- The composite foreign key makes it impossible for the listing and the security to disagree, as for `trades` (§4.5).
- An index has no security, so it cannot be an entry.

**Default list (Confirmed, OQ-099, OQ-103).** A user has exactly one default list.
- The list created at registration is the default at first. The user can make any other of their lists the default, which does not change the display order.
- The default list can be renamed, and deleted if the user has another one. The remaining list with the lowest `position` then becomes the default in the same transaction.
- The last remaining list cannot be deleted, except together with the user (§4.8).

The index guarantees at most one default; the application guarantees that there is always one. It creates, deletes, reorders and changes the default while it holds the lock on the user's row, so parallel requests can neither remove the last list nor leave the user without a default. The columns and keys in this section are the Proposed way to enforce the confirmed rules, except those of `watchlists` itself, which M4 created (M4-5). It has only `created_at` of the timestamps, and the server may only insert.

### 4.4 Accounts module

A user has one virtual **account**, and the account has **portfolios**. A portfolio is one complete run of paper trading: starting capital, cash ledger, orders, trades, holdings and P&L. Exactly one is active. Resetting archives it and opens a new one ([ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md)).

**As built in M2 (M2-3).** `backend/migrations/0003_accounts.sql` leaves out what nothing would fill or check yet: `accounts.currency`, `updated_at`, `UNIQUE (id, account_id)` on `portfolios`, and `trade_id`, `description` and the three entry types of a trade in the ledger. Each is added by the migration of the milestone that needs it.

**`accounts`** (virtual account)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK; the row every money-moving transaction locks first |
| `user_id` | `uuid` | NOT NULL; FK → `users.id`; `UNIQUE (user_id)` |
| `account_kind` | `text` | `CHECK (account_kind = 'PAPER')`: real accounts are impossible in the MVP schema |
| `currency` | `text` | `CHECK (currency = 'INR')` |
| `created_at`, `updated_at` | `timestamptz` | |

**`portfolios`**

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `account_id` | `uuid` | NOT NULL; FK → `accounts.id` |
| `status` | `text` | `ACTIVE` \| `ARCHIVED` |
| `initial_capital_paise` | `BIGINT` | `100000000` (₹10,00,000) |
| `cash_balance_paise` | `BIGINT` | `CHECK (cash_balance_paise >= 0)`; projection of the ledger |
| `realized_pnl_gross_paise` | `BIGINT` | Projection: sum over holdings, before charges |
| `realized_pnl_net_paise` | `BIGINT` | Projection: sum over holdings, after charges |
| `charges_total_paise` | `BIGINT` | Projection: all charges ever paid, including those on shares still held |
| `version` | `BIGINT` | Incremented on every change; lets devices tell whether their copy is current |
| `created_at`, `updated_at` | `timestamptz` | |
| `archived_at` | `timestamptz` | NULL while active |

Constraints: `UNIQUE (account_id) WHERE status = 'ACTIVE'`; `archived_at` is set exactly if the status is `ARCHIVED`; capital above zero, charges not negative, version at least 1; `UNIQUE (id, account_id)` as a composite foreign-key target, once a table needs it. The server cannot change the owner, the capital or the creation time.

**Future multiple portfolios.** Everything tied to trading already belongs to a portfolio rather than to the user, so supporting several at once means relaxing the one-active constraint and adding a name and a selector. Existing rows do not move. This is not part of the initial release.

**`cash_ledger_entries`** (append-only)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `portfolio_id` | `uuid` | NOT NULL; FK → `portfolios.id` |
| `entry_type` | `text` | `INITIAL_CREDIT` \| `BUY_DEBIT` \| `SELL_CREDIT` \| `CHARGES_DEBIT` |
| `amount_paise` | `BIGINT` | Signed; `CHECK (amount_paise <> 0)` |
| `balance_after_paise` | `BIGINT` | `CHECK (balance_after_paise >= 0)` |
| `trade_id` | `uuid` | NULL; FK → `trades.id`. The foreign key is added in Phase 7, together with `trades` (OQ-098). |
| `description` | `text` | |
| `created_at` | `timestamptz` | |

Indexes: `(portfolio_id, created_at, id)` for paginated history, read backwards; `UNIQUE (portfolio_id) WHERE entry_type = 'INITIAL_CREDIT'`, so that the capital is credited only once (M2-4). While that is the only type, `balance_after_paise` must equal `amount_paise`. Entries are never edited, and never deleted one by one: the application database role has no `UPDATE` or `DELETE` on this table (Confirmed, P3-D6; the rights are in [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md#roles)). The single exception is deletion of the whole account (§4.8). Invariant: `portfolios.cash_balance_paise = SUM(amount_paise)` per portfolio. Both are written in one transaction, and tests check the sum. PostgreSQL itself does not enforce it; whether it should is OQ-104.

A trade posts one gross entry (`BUY_DEBIT` or `SELL_CREDIT`) and, if its charges are above zero, one `CHARGES_DEBIT`. The seven-way breakdown lives in `trade_charges`, not in the ledger.

Single-entry ledger with per-portfolio running balances (not double-entry bookkeeping): there is only one party per portfolio and no counterparties to reconcile. Double-entry was considered and judged over-engineering for paper trading; revisit if transfers between portfolios are ever introduced.

**`holdings`** (Confirmed: one row per security within a portfolio, OQ-015)

| Column | Type | Notes |
|---|---|---|
| `portfolio_id` | `uuid` | FK → `portfolios.id` |
| `security_id` | `uuid` | FK → `securities.id`; the unit of ownership |
| `quantity` | `BIGINT` | `CHECK (quantity >= 0)` |
| `cost_basis_paise` | `BIGINT` | Total purchase value of the shares still held, **excluding** charges. Average cost = `cost_basis_paise / quantity`, derived when needed. |
| `open_buy_charges_paise` | `BIGINT` | Purchase charges belonging to the shares still held; `>= 0` |
| `realized_pnl_gross_paise` | `BIGINT` | Cumulative, before charges |
| `realized_pnl_net_paise` | `BIGINT` | Cumulative, after the purchase and sale charges of the shares sold |
| `closing_quote` | `jsonb` | NULL while the portfolio is active. Set once by a reset for shares still held: the price in paise used to value them, with its provenance. |
| `first_bought_at`, `updated_at` | `timestamptz` | |
| PK | | `(portfolio_id, security_id)` |

`CHECK ((quantity > 0 AND cost_basis_paise > 0) OR (quantity = 0 AND cost_basis_paise = 0 AND open_buy_charges_paise = 0))`.

Rows with `quantity = 0` are kept to preserve realised P&L history. API listings filter them out by default.

**Holdings are a projection of trades.** Replaying a portfolio's trades in order must reproduce every holding exactly; a test asserts this.

**Cross-exchange trading.** The sell check compares the order quantity with the holding of the *listing's security*, whichever exchange the shares were bought on. There is no per-exchange sub-balance. The exchange breakdown of past activity comes from `trades.instrument_id`.

**Valuation query.** `holdings` → `securities` → the instrument with `is_primary` → its latest quote. One holding therefore always has one price. An archived portfolio uses `closing_quote` instead, so its result stays fixed. If the security has no active listing, the last known price of its last primary listing is used and flagged `STALE`.

### 4.5 Trading module

**`orders`**

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `account_id` | `uuid` | NOT NULL; scope of the idempotency key |
| `portfolio_id` | `uuid` | NOT NULL; composite FK `(portfolio_id, account_id)` → `portfolios (id, account_id)` |
| `instrument_id` | `uuid` | FK → `instruments.id`: the listing, and so the exchange, the order was placed on. The security is reached through it. |
| `client_order_id` | `text` | NOT NULL; the idempotency key, a UUID in its canonical lower-case form |
| `request_hash` | `bytea` | NOT NULL; SHA-256 of the canonical request body |
| `side` | `text` | `BUY` \| `SELL` |
| `order_type` | `text` | `MARKET` (future: `LIMIT`, `SL`, `SL_M`) |
| `product_type` | `text` | `DELIVERY` |
| `quantity` | `BIGINT` | `> 0` |
| `limit_price_paise` | `BIGINT` | NULL (future) |
| `status` | `text` | `RECEIVED` \| `REJECTED` \| `FILLED` (future states added by migration) |
| `filled_quantity` | `BIGINT` | `CHECK (filled_quantity BETWEEN 0 AND quantity)` |
| `filled_value_paise` | `BIGINT` | Total value of its fills; 0 until filled. The average fill price is derived as value ÷ filled quantity, so it stays exact if partial fills are added. |
| `rejection_code` | `text` | NULL; required when `REJECTED` (`CHECK`) |
| `rejection_message` | `text` | NULL |
| `execution_provider` | `text` | NOT NULL, for example `paper` |
| `market_session` | `text` | Session at submission (`PRE_OPEN`, `OPEN`, `CLOSED`, `DEMO`) |
| `created_at`, `updated_at` | `timestamptz` | |

Indexes: `UNIQUE (account_id, client_order_id)`; `(portfolio_id, created_at DESC, id DESC)`; `(portfolio_id, status)`; `UNIQUE (id, portfolio_id, instrument_id)` as a composite foreign-key target for `trades`.

**The order row is the idempotency record.** `client_order_id` and `request_hash` live on it, so the key and the order are always committed together; there is no separate idempotency table to fall out of step. The key is unique per **account**, not per portfolio, so a delayed retry of an order placed before a reset returns that order instead of trading in the new portfolio.

**`order_events`** (append-only audit of transitions)

`id uuid PK`, `order_id uuid FK → orders`, `from_status text NULL`, `to_status text NOT NULL`, `reason_code text NULL`, `created_at timestamptz`. Index `(order_id, created_at)`. The sequence of events follows from `from_status` and `to_status`, not from `created_at` or `id`.

**`trades`** (fills of user orders; append-only)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `order_id` | `uuid` | NOT NULL |
| `portfolio_id` | `uuid` | NOT NULL; denormalised for history queries |
| `instrument_id` | `uuid` | NOT NULL; the listing on which execution occurred |
| `security_id` | `uuid` | NOT NULL; the holding this trade affected |
| `side` | `text` | `BUY` \| `SELL` |
| `quantity` | `BIGINT` | `> 0` |
| `price_paise` | `BIGINT` | `> 0` |
| `gross_value_paise` | `BIGINT` | price × quantity, exact |
| `charges_total_paise` | `BIGINT` | `>= 0`; equals the sum of the trade's `trade_charges` rows |
| `charge_schedule_version` | `text` | NOT NULL; FK → `charge_schedules.version` |
| `net_value_paise` | `BIGINT` | Size of the net cash movement. Buy: gross + charges (cash out). Sell: gross − charges (cash in; negative if charges exceed the sale value). |
| `cost_removed_paise` | `BIGINT` | NULL for buys; cost basis released by this sale |
| `buy_charges_allocated_paise` | `BIGINT` | NULL for buys; share of earlier purchase charges released by this sale |
| `realized_pnl_gross_paise` | `BIGINT` | NULL for buys; `gross_value − cost_removed` |
| `realized_pnl_net_paise` | `BIGINT` | NULL for buys; `realized_pnl_gross − buy_charges_allocated − charges_total` |
| `reference_quote` | `jsonb` | NOT NULL; immutable snapshot of the quote used: bid, ask and LTP (in paise), `as_of`, `seq` and full provenance |
| `source_type` | `text` | `PAPER_EXECUTION` |
| `execution_provider` | `text` | `paper` |
| `executed_at` | `timestamptz` | |

Foreign keys: `(order_id, portfolio_id, instrument_id)` → `orders (id, portfolio_id, instrument_id)`, so a trade cannot disagree with its order; `(instrument_id, security_id)` → `instruments (id, security_id)`, so it cannot be booked to the wrong security. Because an index has no security, the second key also makes a trade on an index impossible.

Indexes: `(portfolio_id, executed_at DESC, id DESC)`; `(portfolio_id, security_id, executed_at)` for holdings replay and day P&L; `(order_id)`.

**`charge_schedules`** (Confirmed requirement, OQ-021; design Proposed)

`version text PK`, `effective_from timestamptz NOT NULL`, `effective_to timestamptz NULL`, `is_illustrative boolean NOT NULL`, `source_note text NOT NULL` (where the rates came from and when they were checked), `created_at`. Effective ranges must not overlap. A schedule is **immutable** once created: changing a rate means adding a version.

**`charge_rules`** (one row per component of a schedule)

| Column | Type | Notes |
|---|---|---|
| `id` | `uuid` | PK |
| `schedule_version` | `text` | FK → `charge_schedules.version` |
| `component` | `text` | `BROKERAGE` \| `STT` \| `EXCHANGE_TRANSACTION` \| `SEBI_TURNOVER` \| `STAMP_DUTY` \| `GST` \| `DP` |
| `exchange_code` | `text` | NULL = all exchanges; set where a rate differs between NSE and BSE |
| `applies_to_buy`, `applies_to_sell` | `boolean` | Side applicability |
| `calculation` | `text` | `RATE_ON_VALUE` \| `RATE_ON_CHARGES` \| `FLAT_PER_TRADE` \| `FLAT_PER_SECURITY_PER_DAY` |
| `rate` | `NUMERIC(10,8)` | Fraction; required by the two `RATE_` calculations |
| `flat_amount_paise`, `min_amount_paise`, `max_amount_paise` | `BIGINT` | NULL where unused |
| `base_components` | `text[]` | For `RATE_ON_CHARGES`: the components that form the base (used by GST) |

`UNIQUE NULLS NOT DISTINCT (schedule_version, component, exchange_code)` (needs PostgreSQL 15+). An exchange-specific rule takes precedence over the general one. A schedule must define all seven components; a component that does not apply has a zero rate rather than a missing row.

**`trade_charges`** (append-only)

| Column | Type | Notes |
|---|---|---|
| `trade_id` | `uuid` | FK → `trades.id` |
| `component` | `text` | As above |
| `amount_paise` | `BIGINT` | `>= 0` |
| `base_amount_paise` | `BIGINT` | `>= 0`; the value the rate was applied to; NULL for flat charges |
| `rate` | `NUMERIC(10,8)` | `>= 0`; the rate applied; NULL for flat charges |
| PK | | `(trade_id, component)` |

Every trade has all seven rows, including zeros. Amounts are copied, never recomputed, so historical trades do not change when a new schedule takes effect. The calculation rules are in [ARCHITECTURE.md §11.6](ARCHITECTURE.md#116-trading-charges).

### 4.6 Market-data module

**`candles`**

| Column | Type | Notes |
|---|---|---|
| `instrument_id` | `uuid` | FK → `instruments.id` |
| `interval` | `text` | `1m` \| `1d` (stored intervals) |
| `bucket_start` | `timestamptz` | UTC start of the bucket; for `1d`, 00:00 IST of the trading date expressed in UTC, in both session modes |
| `open`, `high`, `low`, `close` | `BIGINT` | Paise for a listing; hundredths of a point for an index. `CHECK (low <= open AND low <= close AND high >= open AND high >= close AND low > 0)` |
| `volume` | `BIGINT` | `>= 0` |
| `source_type` | `text` | `SYNTHETIC_HISTORICAL` for every completed simulator candle, including live-aggregated ones ([MARKET_SIMULATION.md §8.1](MARKET_SIMULATION.md)); future `REAL_HISTORICAL` |
| `provider_code` | `text` | |
| PK | | `(instrument_id, interval, bucket_start)` |

Only `1m` and `1d` are stored. `5m`, `15m` and `1h` are aggregated at query time from `1m` (cheap: one day of `1m` is ≤ 375 rows). Only completed buckets are persisted; the in-progress candle lives in memory.

A database holds simulated market data or real market data, never both (Confirmed, OQ-075), so every row in this table is of the same kind. `market_data_mode` below enforces it.

Volume estimate, exchange mode: ~100 listings × 375 one-minute candles/day ≈ 37,500 rows/day; 30 trading days ≈ 1.1 M rows; 2 years of daily candles ≈ 50,000 rows. Demo mode runs 1,440 minutes a day, so the same window is ≈ 4.3 M rows. Plain Postgres with the composite primary key handles both, so TimescaleDB is not justified (OQ-067). Retention for `1m` is configurable (Proposed: the most recent 30 trading days; `1d` is kept indefinitely).

**`market_data_mode`** (one row; Confirmed, P3-D7 and M1-6; exists since M1): `only_row boolean` (PK, always true, so a second row is impossible), `mode text` (`SIMULATED` \| `REAL`), `set_at timestamptz`, all NOT NULL. Written by the first server that starts, after its providers were approved, and never changed: `bullion_app` may only read and insert. The data-mode policy reads it at startup ([ARCHITECTURE.md §7.5](ARCHITECTURE.md#75-data-mode-policy)). Replacing a provider with another of the same kind does not affect it. Portfolios are covered too, because one built on simulated prices must not later be valued at real ones.

**`simulation_runs`** (Proposed; what the stored simulated data was generated with)

`id uuid PK`, `seed bigint`, `params_hash bytea`, `engine_version text`, `session_mode text` (`EXCHANGE` \| `DEMO_24H`), `history_from date`, `is_active boolean`, `created_at`. `UNIQUE (is_active) WHERE is_active` allows one active run per database. Startup compares the configuration with the active run and refuses to start on a mismatch, so exchange-mode and demo-mode data cannot be mixed.

**`simulation_checkpoints`**

| Column | Type | Notes |
|---|---|---|
| `entity_type` | `text` | `SECURITY` \| `INSTRUMENT` |
| `entity_id` | `uuid` | |
| `state` | `jsonb` | Simulator state (fair value, step index, session OHLCV and volume, in-progress `1m` bucket), versioned by `state_version` |
| `state_version` | `int` | Simulator state schema version |
| `checkpoint_at` | `timestamptz` | Simulated time the state corresponds to |
| PK | | `(entity_type, entity_id)` |

Used for restart continuity ([MARKET_SIMULATION.md §8.3](MARKET_SIMULATION.md#83-restart-continuity-and-deterministic-recovery)).

Ticks are **not** persisted in the MVP (Proposed, OQ-027).

### 4.7 Audit

**`audit_log`** (append-only)

`id uuid PK`, `actor_user_id uuid NULL` (NULL for system), `action text` (for example `USER_REGISTERED`, `SESSION_REVOKED`, `REFRESH_TOKEN_REUSE_DETECTED`, `ACCOUNT_DELETED`, `ORDER_REJECTED`), `entity_type text`, `entity_id uuid NULL`, `metadata jsonb` (no secrets, no passwords, minimal personal data), `request_id text`, `created_at timestamptz`. Index `(actor_user_id, created_at DESC)`, `(action, created_at DESC)`. The retention period is subject to legal review. `actor_user_id` is itself an identity link and is cleared on account deletion (§4.8).

**As built in M4 (M4-5):** `id`, `actor_user_id` (cleared if the user is deleted), `action`, which permits only `USER_REGISTERED`, `request_id` and `created_at`, with the first index. The server may only insert. **M5 (M5-7)** adds `session_id`, without a foreign key because an entry outlives its session, and the actions `SESSION_REVOKED` and `REFRESH_TOKEN_REUSE_DETECTED`. Failed logins are not stored (M5-10). **M6 (M6-12)** adds the actions `EMAIL_VERIFIED` and `PASSWORD_RESET`; requested codes and wrong attempts are not stored here. Later milestones add what their events need.

**M7 (M7-6, M7-D1, M7-D2, `0007_deletion_and_cleanup.sql`)** adds the action `ACCOUNT_DELETED` and rules that PostgreSQL enforces. They replace the plain column `session_id` of M5; the entry still outlives its session.
- **The session of an entry belongs to its user:** a foreign key over `(session_id, actor_user_id)`, and a `CHECK` that a session needs a user. An entry with the session of somebody else, or with one that does not exist, is refused.
- **If the session is removed, only its ID is cleared** (`ON DELETE SET NULL (session_id)`). User, action, request ID and time stay, so a later deletion still finds the entry by its user.
- `request_id` may be empty only if the entry has no user.
- An index on `session_id` where it is set. Without it, removing one session would read the whole table.

Order transitions are audited in `order_events` and money in `cash_ledger_entries`; `audit_log` covers security and administrative events, so the same fact is not recorded twice.

### 4.8 Portfolio reset and account deletion

Both requirements are **Confirmed** (OQ-018, OQ-041). They are different operations and share no code path. Decision record: [ADR-0007](adr/0007-portfolio-reset-and-account-deletion.md).

| | Portfolio reset | Account deletion |
|---|---|---|
| Purpose | Start paper trading again | Leave Bullion |
| User, login, sessions | Kept | Deleted |
| Watchlists, app preferences | Kept | Deleted |
| Cash, holdings, P&L | New portfolio: ₹10,00,000, no holdings, zero P&L | Deleted |
| Open orders | Cancelled (none can exist while only market orders are supported) | Deleted |
| Past orders, trades, ledger | Archived: moved to the read-only Portfolio History, unchanged in the database | **Deleted** |
| Reversible | No | No |

**Reset** runs in one transaction: lock the account row → check that the request names the active portfolio → cancel any open orders → record the closing price of each open holding → mark the portfolio `ARCHIVED` → insert a new `ACTIVE` portfolio and its `INITIAL_CREDIT` entry → commit. Apart from cancelling open orders, which is a normal state change, no existing order, trade or ledger row is edited or deleted, so the append-only rules hold. The normal views query only the active portfolio, which is what gives the user a fresh start.

**Portfolio History (Confirmed, OQ-087).** Users can open archived portfolios in a separate, read-only section and see their orders, trades, ledger, final holdings and P&L. Every write path requires an `ACTIVE` portfolio under the account lock, so an archived one cannot change. Archived portfolios are kept until the account is deleted. The app must say, before the user confirms a reset, that the old portfolio moves to Portfolio History and is not erased.

No server-side table for app preferences exists yet. Display settings can live on the device, where neither the reset endpoint nor another device affects them; the app clears them when the account is deleted. If any are stored on the server later, they belong to the user, not the portfolio.

**Deletion** runs in one transaction under the account lock and removes, in foreign-key order: ledger entries, trade charges, trades, order events, orders, holdings, portfolios (archived ones included), the account, watchlists, codes, tokens, sessions and the user.
- **As built in M7 (M7-1, M7-7, `0007_deletion_and_cleanup.sql`),** it removes what exists today: ledger entries, portfolios, the account and the user. Sessions with their tokens, codes, attempts and watchlists go with the user by cascade. Phase 7 must add the trading tables. **Every migration with a new table of user data replaces the function;** a test that searches every table fails otherwise.
- **The function checks once more** that the user has an account and still has the compared password hash, and that the session is theirs and live. Otherwise it changes nothing. The order of checks and locks is in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md#deleting-an-account).
- "Append-only" therefore means that no entry can be altered or singled out. It does not mean that data outlives its owner.
- The application role cannot delete from append-only tables. A single narrowly scoped database function, `delete_user`, callable only for a whole account, does it (Confirmed, P3-D5, M7-1, OQ-102).
- Foreign keys from trading tables to `accounts` and `users` do **not** cascade, so deleting a user row by mistake fails instead of erasing a history.
- In `audit_log`, the IDs of the user, the session and the request are cleared (M7-6). The entries stay, and one `ACCOUNT_DELETED` is added with only its ID, action and time.
- **It cannot be undone, and no backups exist today.** Later backups will contain the data until they expire, and their period must be stated in the privacy notice. What else a deletion does not reach is listed in [COMPLIANCE_AND_DATA.md §8.4](COMPLIANCE_AND_DATA.md#84-account-deletion).

**What may be retained.** Only records that a legal or security obligation independently requires. **None is assumed**, and whether one applies is not settled (OQ-042). Trading records are not kept on the strength of a blanket one-year rule. If legal review identifies an obligation, the record types, reason and period are documented, and those records are stored apart from product data ([COMPLIANCE_AND_DATA.md §8.4](COMPLIANCE_AND_DATA.md#84-account-deletion)). ⚖ Review.

## 5. Entity relationships

```mermaid
erDiagram
    users ||--o{ auth_sessions : "signs in"
    auth_sessions ||--|{ refresh_tokens : rotates
    users ||--o{ email_codes : "is sent"
    users ||--o{ wrong_email_codes : "enters"
    users ||--|| accounts : owns
    users ||--o{ watchlists : owns
    watchlists ||--o{ watchlist_items : contains
    instruments ||--o{ watchlist_items : "watched as"
    securities ||--o{ watchlist_items : "at most once per list"
    exchanges |o--o{ instruments : lists
    exchanges ||--o{ market_holidays : observes
    exchanges ||--o{ calendar_years : "verified for"
    companies ||--|{ securities : issues
    securities |o--o{ instruments : "listed as"
    instruments ||--o{ provider_instrument_mappings : "mapped by"
    instruments ||--o{ index_constituents : "index of"
    securities ||--o{ index_constituents : "member of"
    instruments ||--o{ candles : has
    accounts ||--|{ portfolios : "active and archived"
    portfolios ||--|{ cash_ledger_entries : records
    portfolios ||--o{ holdings : holds
    securities ||--o{ holdings : "held as"
    portfolios ||--o{ orders : places
    instruments ||--o{ orders : "ordered on"
    orders ||--|{ order_events : transitions
    orders ||--o{ trades : "filled by"
    instruments ||--o{ trades : "executed on"
    trades |o--|{ cash_ledger_entries : "settles via"
    trades ||--|{ trade_charges : "charged with"
    charge_schedules ||--|{ charge_rules : defines
    charge_schedules ||--o{ trades : "applied to"
```

## 6. Key transactional patterns

**Every order** starts the same way: `BEGIN` → `SELECT … FROM accounts WHERE id=$1 FOR UPDATE` → look up `(account_id, client_order_id)` → if found, `ROLLBACK` and return the stored order. The lookup happens **after** the lock ([ARCHITECTURE.md §11.4](ARCHITECTURE.md#114-idempotency-mvp-required)). Then load the portfolio named in the request and check that it is the active one. How the application layer enforces this sequence, and which component writes each table, is in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md). Column names below omit the `_paise` suffix for readability.

**Buy (MVP):** insert `orders(RECEIVED)` + event → paper fill and charges computed in memory → verify `cash_balance >= net_value` → insert `trades` and seven `trade_charges` → insert ledger `BUY_DEBIT` and `CHARGES_DEBIT` → upsert `holdings` by `security_id` (`quantity += q`, `cost_basis += gross_value`, `open_buy_charges += charges_total`) → update `portfolios` → update `orders(FILLED)` + event → `COMMIT`.

**Sell (MVP):** as above, but verify `holdings.quantity >= q` for the listing's security, and `cash_balance + net_value >= 0` (charges can exceed a very small sale). Then release cost and purchase charges in proportion to the quantity sold, record gross and net realised P&L on the trade and the holding, and post `SELL_CREDIT` and `CHARGES_DEBIT`. A sale does not change the average cost of the remaining shares, beyond the paisa rounding of the released cost.

If a check fails, the order is updated to `REJECTED` with its code and **committed**; no trade, ledger or holding row is written.

**Lock ordering:** always the account row first, then holdings. Orders, resets and account deletion all take this lock, from any device, so they run one at a time per account and cannot deadlock with each other. After the account, a deletion locks the user and then every session by ID. All orders of locks are in [ADR-0008](adr/0008-unit-of-work-and-account-lock.md#the-transactions-for-email-codes).

## 7. Migrations

- SQLx migrations in `backend/migrations/`, forward-only, applied by a separate, explicit command and never by the server, which refuses to start with an outdated schema (Confirmed, P3-D2). They run under their own database role (Confirmed, P3-D6). The server also refuses a newer schema, or a migration whose content changed (M1-3). See [ADR-0009](adr/0009-postgresql-startup-migrations-and-roles.md).
- Never edit a migration that was merged: its content is part of the check. Add a new one.
- After a change of a migration or a query, run `npm run db:prepare` and commit `backend/.sqlx/`.
- `_sqlx_migrations` belongs to SQLx and lists what was applied. The server reads it.
- The roles `bullion_migrator` and `bullion_app` are created by `npm run db:roles`, not by a migration, because they belong to the whole PostgreSQL server and have passwords.
- Reference data (exchanges, the 50 companies, OQ-082) is loaded by the instrument sync job from the `local` provider, not by migrations, so it stays provider-driven.
- Seed data for development (demo users) lives separately from migrations.

## 8. Deliberately excluded

Tick storage, partitioning, TimescaleDB, double-entry accounting, corporate-action tables (including ISIN succession), portfolio snapshots/value history, multi-currency, real-account tables.

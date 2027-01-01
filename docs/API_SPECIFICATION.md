# Bullion — API Specification

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23. The behaviour these contracts express is **Confirmed** for security holdings (OQ-015), charges (OQ-021), authentication (OQ-010 to OQ-012), portfolio reset (OQ-018), account deletion (OQ-041), real/simulated separation (OQ-075), email codes (OQ-086), Portfolio History (OQ-087), and the WebSocket contract format and its testing (OQ-062, OQ-089). Paths, field names, codes and limits are **Proposed**, unless marked otherwise. For endpoints that exist, the generated [`contracts/openapi.json`](../contracts/openapi.json) is the source of truth; this document also describes those that are planned. |
| **Last updated** | 2027-01-02 |
| **Related** | [ARCHITECTURE](ARCHITECTURE.md) · [DATABASE_DESIGN](DATABASE_DESIGN.md) · [MARKET_SIMULATION](MARKET_SIMULATION.md) · [OPEN_QUESTIONS](OPEN_QUESTIONS.md) |

---

## 1. Principles

1. **Provider-independent.** Requests and responses use only canonical models and internal UUIDs. No vendor symbol, token, field name or error text appears in any contract. Changing a provider changes the values inside `provenance`, never the shape of a payload.
2. **Provenance on all market data.** Every quote, depth, candle and index payload carries a `provenance` object ([ARCHITECTURE.md §6.4](ARCHITECTURE.md#64-provenance-object)).
3. **Exact numbers.** Amounts are JSON strings in rupees, converted exactly from the whole paise held by the backend.
4. **User-scoped.** Authenticated resources are implicitly the caller's; there are no user IDs in paths.
5. **Stable error codes.** Clients branch on `code`, never on `detail` text.

## 2. Contract tooling

The WebSocket approach (OQ-089) and the REST approach (OQ-061), including `utoipa` and `openapi-typescript`, are **Confirmed**. Other named libraries are candidates.

| Concern | Approach | Alternatives considered |
|---|---|---|
| REST contract (Confirmed, OQ-061) | Generate OpenAPI 3.1 from Rust types and handlers with **`utoipa`**. Commit the output to `contracts/openapi.json`. CI regenerates it and fails on drift. | Hand-written OpenAPI (drifts from code); `aide` (less widely adopted). |
| TypeScript client (generation Confirmed, OQ-061) | Generate types from `openapi.json` with **`openapi-typescript`** and wrap them in a thin typed fetch client. Regenerated in CI; drift fails the build. | Full generated SDK (`orval`, `openapi-generator`): heavier output, more opinions. |
| WebSocket contract (Confirmed, OQ-089) | Message types are defined once, as Rust types in the `api` crate. A **JSON Schema is generated from them** into `contracts/ws.schema.json`, and TypeScript types are generated from the schema. CI regenerates both and fails on drift. Nobody edits the schema by hand. Candidate library: `schemars`. | AsyncAPI document; hand-written TS types (risk of drift). |

### 2.1 Rules of the REST contract (Confirmed 2026-12-26, OQ-097)

`npm run contracts:generate` writes `contracts/openapi.json` and `contracts/generated/openapi.ts`. `npm run check:contracts` fails if either differs from what the code generates, so an edit by hand cannot stay. The server does not serve the document.

- **Only what exists.** Endpoints appear with their implementation. Comments on response types in the `api` crate are published, so they must not mention how the server works inside. `domain` and `application` types are never described directly.
- **An optional field is left out when it has no value; it is never `null`.** A nullable field is always present, and `null` has a meaning. A field is never both.
- **Enums that can grow** use `x-extensible-enum` instead of `enum`, for example feature names and error codes. In TypeScript they list the known values and accept any other string, so the app needs a default branch. Enums that cannot grow use `enum`.
- **No floating-point numbers.** Every integer has a maximum that JavaScript can represent exactly.
- **`X-Request-Id`** is an optional parameter of every operation and a required header of every response of the application.
- **Shared responses.** Every operation lists `400`, `414` and `431` without a body (§3.5) and `500` as problem details. There is no `default` response, because it would also claim a body for the first three. When an operation takes a request body, its `400` can be either form, so its description must say that the body can be missing.
- **`404` for an unknown path and `405`** belong to no operation. The introduction of the document describes them.
- The document has its own version, which is not that of a crate.

## 3. Conventions

### 3.1 Base URL and versioning
- REST: `https://<host>/api/v1/...`; WebSocket: `wss://<host>/api/v1/ws`.
- Breaking changes require `/api/v2`. Additive changes (new optional fields, new endpoints, new enum values documented as extensible) are non-breaking. **Clients must ignore unknown fields and tolerate unknown enum values** (render them as "unknown").
- The WebSocket protocol carries its own `protocol_version` in the `welcome` frame.

### 3.2 Headers
| Header | Direction | Use |
|---|---|---|
| `Authorization: Bearer <access_token>` | Request | All authenticated endpoints |
| `Idempotency-Key: <uuid>` | Request | **Required** on `POST /orders`; optional on other non-idempotent POSTs |
| `X-Request-Id` | Both | The server always returns one: `req_` followed by a UUIDv7. A client may send its own; it is used only if it has 1–64 characters from `A–Z a–z 0–9 _ -`, otherwise it is replaced. |
| `Content-Type: application/json` | Both | Errors use `application/problem+json` |

### 3.3 Data formats
| Kind | Format | Example |
|---|---|---|
| IDs | UUID string | `"0193f2a4-…"` |
| Money, price | Decimal string in rupees, exactly 2 dp. More decimals in a request are rejected, never rounded. (Confirmed, OQ-065) | `"2450.05"` |
| Average cost | Decimal string, 4 dp; derived for display | `"103.5000"` |
| Index value | Decimal string, 2 dp, in points, not rupees | `"10234.50"` |
| Percent | Decimal string, 2 dp, in percent units | `"-1.37"` |
| Quantity, volume | JSON integer | `25` |
| Timestamps | RFC 3339 UTC with `Z` | `"2026-12-18T04:31:00Z"` |
| Trading date | `YYYY-MM-DD` (IST date) | `"2026-12-18"` |
| Enums | `UPPER_SNAKE_CASE` strings | `"FILLED"` |
| Field names | `snake_case` | |

The server never formats for display (no `₹`, no lakh/crore grouping, no IST conversion); the app does that. All amounts are shown to users in rupees; paise as an internal unit never appear in the API or the app. The app calculates with these strings only through exact decimal arithmetic, never as a JavaScript `number` (Confirmed, OQ-065).

### 3.4 Pagination
Cursor-based for all lists that can grow (orders, trades, ledger, search):

```
GET /api/v1/orders?limit=50&cursor=<opaque>
```
```json
{ "data": [ ... ], "page": { "next_cursor": "eyJ0IjoiMjAyNi0xMi0xOFQwNDozMTowMFoiLCJpZCI6Ii4uLiJ9", "limit": 50 } }
```
- `limit`: default 50, maximum 200.
- The cursor is opaque (base64url of the last `(created_at, id)`); `next_cursor = null` on the last page.
- Ordering is newest first unless documented otherwise. Cursors are stable under concurrent inserts.
- **A wrong value is never corrected silently (Confirmed 2026-12-30, D2 of M5).** A `limit` outside 1 to 200 or a cursor that the server did not make gives `422 VALIDATION_FAILED`. So does either of them twice.
- The session list (§5.2) is the first list that is built. A list has no snapshot: each page shows what is true at that moment.
- **A clock that is set back** can give a new record an older time than one that was shown already. It may then be missing until the list is loaded again from the first page.

### 3.5 Errors
RFC 9457 problem details with a stable `code` extension (Confirmed, OQ-063). The individual codes below are Proposed, except those that the server uses:
- since M6 of Phase 2 (Confirmed 2026-12-26): `MALFORMED_REQUEST`, `NOT_FOUND`, `METHOD_NOT_ALLOWED`, `REQUEST_TIMEOUT`, `PAYLOAD_TOO_LARGE`, `UNSUPPORTED_MEDIA_TYPE` and `INTERNAL_ERROR`;
- since M4 of Phase 3 (Confirmed 2026-12-29, M4-7): `UNAUTHENTICATED`, `TOKEN_EXPIRED`, `EMAIL_ALREADY_REGISTERED`, `VALIDATION_FAILED`, `RATE_LIMITED`, `SERVICE_UNAVAILABLE` and `COMMIT_OUTCOME_UNKNOWN`;
- since M5 of Phase 3 (Confirmed 2026-12-30, M5-14): `INVALID_CREDENTIALS`;
- since M6 of Phase 3 (Confirmed 2026-12-30, M6-15): `EMAIL_ALREADY_VERIFIED`, `CODE_INVALID_OR_EXPIRED`, `CODE_RESEND_TOO_SOON` and `EMAIL_UNAVAILABLE`;
- since M7 of Phase 3 (Confirmed 2026-12-31, M7-4): `PASSWORD_INCORRECT`.

```json
{
  "type": "https://bullion.invalid/problems/validation-failed",
  "title": "Validation failed",
  "status": 422,
  "code": "VALIDATION_FAILED",
  "detail": "One field is invalid.",
  "request_id": "req_0193f2a4-…",
  "errors": [ { "field": "quantity", "code": "MUST_BE_POSITIVE" } ]
}
```
(`bullion.invalid` is a placeholder; the real domain is decided at deployment.)

| HTTP | Typical `code`s |
|---|---|
| 400 | `MALFORMED_REQUEST` |
| 401 | `UNAUTHENTICATED`, `TOKEN_EXPIRED`, `INVALID_CREDENTIALS` |
| 403 | `FORBIDDEN`, `EMAIL_NOT_VERIFIED` |
| 404 | `NOT_FOUND` (also returned for resources owned by another user) |
| 405 | `METHOD_NOT_ALLOWED` |
| 408 | `REQUEST_TIMEOUT` |
| 409 | `CONFLICT`, `EMAIL_ALREADY_REGISTERED`, `EMAIL_ALREADY_VERIFIED`, `PORTFOLIO_NOT_ACTIVE` |
| 413 | `PAYLOAD_TOO_LARGE` |
| 415 | `UNSUPPORTED_MEDIA_TYPE` |
| 422 | `VALIDATION_FAILED`, `CODE_INVALID_OR_EXPIRED`, `PASSWORD_INCORRECT`, `IDEMPOTENCY_KEY_REUSED`, `INTERVAL_NOT_SUPPORTED`, `DEPTH_NOT_AVAILABLE`, `RANGE_TOO_LARGE`, `WATCHLIST_LIMIT_REACHED` |
| 429 | `RATE_LIMITED`, `CODE_RESEND_TOO_SOON` (both with `Retry-After`) |
| 503 | `SERVICE_UNAVAILABLE` (with `Retry-After`), `EMAIL_UNAVAILABLE`, `PROVIDER_UNAVAILABLE`, `MARKET_DATA_UNAVAILABLE`, `ACCOUNT_BUSY`, `COMMIT_OUTCOME_UNKNOWN` (orders: for the last two, retry with the same `Idempotency-Key`) |
| 504 | `PROVIDER_TIMEOUT` |
| 500 | `INTERNAL_ERROR` (no details) |

**Transport-level codes.** The first four are raised before any handler runs, so nothing has been processed or stored.

| Code | HTTP | Meaning | Client should |
|---|---|---|---|
| `METHOD_NOT_ALLOWED` | 405 | The path exists but not with this method. The response has an `Allow` header. An unknown path is `404 NOT_FOUND`. | Not retry; it is a bug |
| `PAYLOAD_TOO_LARGE` | 413 | The body exceeds the limit (64 KiB, Confirmed, OQ-096), judged from `Content-Length` or while reading. | Not retry unchanged |
| `UNSUPPORTED_MEDIA_TYPE` | 415 | The endpoint takes a body and `Content-Type` is missing or not `application/json`. Correct type but invalid JSON is `400 MALFORMED_REQUEST`. | Not retry unchanged |
| `REQUEST_TIMEOUT` | 408 | **The client was too slow:** the complete request body did not arrive in time (10 s without progress, Confirmed, OQ-096). | Retry; use the same `Idempotency-Key` on orders |
| `PROVIDER_TIMEOUT` | 504 | **An external provider was too slow:** the backend received the request in full, but a provider it called did not answer in time. The provider is not named. Reserved: no external provider exists yet. | Retry later |

- **`SERVICE_UNAVAILABLE` means that nothing was stored:** the server is busy, or its database is away. Trying again later is safe.
- **`COMMIT_OUTCOME_UNKNOWN` means that everything or nothing was stored,** and the server does not know which. It has no `Retry-After`. An order is repeated with the same `Idempotency-Key`. A registration has no such key and must never be repeated automatically (§5.2). **After a refresh, the client must never send the old token again** (§5.2). Logout, ending a session and verifying an address may be repeated. After a password reset, the user first tries to sign in with the new password (§5.2). **A deletion of the user is never repeated automatically;** `GET /me` shows whether they still exist (§5.2).
- **`EMAIL_UNAVAILABLE` means that this server is set up without a way to send emails.** It has no `Retry-After`, because waiting does not help. It is the same for everyone. If a configured service fails, no answer shows it.
- **`INTERNAL_ERROR` does not prove that nothing was stored or sent.**
- `INVALID_CREDENTIALS` is only for a login. A signed-in user who enters a wrong password gets `422 PASSWORD_INCORRECT`, which says nothing about their session. `UNAUTHENTICATED` is for a token of either kind that cannot be used.
- A `401` always has the header `WWW-Authenticate: Bearer`.
- The fields in `errors[]` have the codes `REQUIRED`, `INVALID`, `TOO_SHORT`, `TOO_LONG`, `TOO_COMMON`, `MUST_BE_TRUE` and `NOT_CURRENT`. More follow with later endpoints, so a client must accept unknown ones.
- `REQUEST_TIMEOUT` is never used for slow work inside the backend or for a slow provider. `PROVIDER_UNAVAILABLE` (503) means a provider refused, failed or is switched off, rather than timed out.
- **There is no general time limit that cuts off a running handler.** It could stop an order in the middle of its commit and report a failure for something that succeeded. Each slow step has its own limit and code instead: `ACCOUNT_BUSY` for the account lock, `COMMIT_OUTCOME_UNKNOWN` for a lost commit, `PROVIDER_TIMEOUT` for a provider.
- If the headers do not arrive within 10 s, there is no request to answer and the connection is simply closed. An idle connection is closed after the same time.
- **Three answers have no problem details and no request ID,** because they are given before a request exists: a bare `400` for something that is not valid HTTP, a bare `414` for an address that is too long, and a bare `431` for headers that are too many or too large. Check the content type before reading an error.
- Problem details are sent with `Cache-Control: no-store`.
- A `504` without a problem-details body comes from a proxy in front of the backend, not from Bullion.

Order business rejections are **not** HTTP errors: they return `201` with `status: "REJECTED"` and a `rejection_code`, because the order is persisted (§6, rule 7).

### 3.6 Validation
Validated at the interface layer before reaching services: UUID formats, enum membership, positive integer quantities, string lengths, time ranges (`from < to`, maximum span per interval), `limit` bounds. All violations are reported together in `errors[]`.

### 3.7 Rate limits
Confirmed (OQ-100), except where noted. The rules and their reasons are in [ADR-0010](adr/0010-security-policy.md#rate-limits-and-failed-logins). Registration and `/me` apply them since M4 of Phase 3, login and sessions since M5, codes since M6. The address is that of the TCP connection; forwarding headers are ignored.

| What | Limit |
|---|---|
| Auth endpoints | 10 requests/min per IP (IPv6: per /64 network) |
| Failed logins | 5 per email and IP, and 30 per IP, in 15 min. Many failures with one email from anywhere delay the answer by up to 4 s, but never refuse it. Wrong passwords at `DELETE /me` count together with failed logins, for the address of the signed-in user (M7-3). |
| Verification and reset emails | One per 60 s, 3 per hour and 10 per day for each user, both kinds together. Not for each address: after a deletion, the same address starts again (OQ-112). |
| Wrong codes | 5 in 15 min and 20 in 24 h for each user and purpose, with the same restriction (OQ-112) |
| Resets caused by one network for one user | 5 emails and 10 wrong codes in 24 h (Confirmed, M6-1). Beyond that nothing is sent or compared, and the answers stay the same. |
| Order placement | 30/min per user (**Proposed**, decided in Phase 7) |
| Everything else | 300/min per user |

`RateLimit-*` response headers are Proposed.

## 4. Shared schemas

```json
// Provenance
{ "source_type": "SIMULATED_LIVE", "is_simulated": true, "provider": "bullion-simulator",
  "delay_seconds": 0, "as_of": "2026-12-18T05:01:12.250Z", "freshness": "FRESH" }

// InstrumentSummary
{ "id": "…", "type": "EQUITY", "exchange": "NSE", "symbol": "EXAMPLE", "display_name": "Example Industries Ltd",
  "security_id": "…", "company_id": "…", "isin": "INE000A01010", "is_primary": true,
  "is_tradable": true, "status": "ACTIVE" }
// For type INDEX: exchange, security_id, company_id and isin are null.

// Security (one share class; the unit of ownership)
{ "id": "…", "isin": "INE000A01010", "display_name": "Example Industries Ltd", "company_id": "…",
  "primary_instrument_id": "…", "listings": [ { /* InstrumentSummary, NSE */ }, { /* InstrumentSummary, BSE */ } ] }

// Quote
{ "instrument_id": "…", "ltp": "2450.05", "change": "12.30", "change_pct": "0.50",
  "open": "2440.00", "high": "2461.90", "low": "2431.15", "prev_close": "2437.75",
  "volume": 1284310, "best_bid": "2450.00", "best_bid_qty": 340, "best_ask": "2450.05",
  "best_ask_qty": 120, "seq": 88123, "provenance": { … } }

// Depth
{ "instrument_id": "…", "bids": [ { "price": "2450.00", "quantity": 340, "orders": 7 } ],
  "asks": [ { "price": "2450.05", "quantity": 120, "orders": 3 } ], "seq": 88123, "provenance": { … } }

// Candle
{ "t": "2026-12-18T04:31:00Z", "o": "2449.10", "h": "2451.00", "l": "2448.55", "c": "2450.05",
  "v": 18230, "complete": true, "src": "s1" }

// Charges (always seven components, zeros included)
{ "total": "22.30", "schedule_version": "illustrative-1", "is_illustrative": true,
  "components": [ { "component": "BROKERAGE", "amount": "10.00" }, { "component": "STT", "amount": "5.00" },
    { "component": "EXCHANGE_TRANSACTION", "amount": "2.00" }, { "component": "SEBI_TURNOVER", "amount": "1.00" },
    { "component": "STAMP_DUTY", "amount": "3.00" }, { "component": "GST", "amount": "1.30" },
    { "component": "DP", "amount": "0.00" } ] }

// Trade (one fill of a user's order)
{ "id": "…", "order_id": "…", "instrument_id": "…", "exchange": "NSE", "symbol": "EXAMPLE",
  "security_id": "…", "isin": "INE000A01010", "side": "BUY", "quantity": 10, "price": "1000.00",
  "gross_value": "10000.00", "charges": { /* Charges */ }, "net_cash_impact": "-10022.30",
  "realized_pnl_gross": null, "realized_pnl_net": null, "executed_at": "2026-12-18T05:01:12.900Z",
  "reference_quote": { "best_bid": "999.95", "best_ask": "1000.00", "ltp": "999.95", "seq": 88123,
    "provenance": { "source_type": "SIMULATED_LIVE", "is_simulated": true, "provider": "bullion-simulator",
      "delay_seconds": 0, "as_of": "2026-12-18T05:01:12.250Z", "freshness": "FRESH" } },
  "provenance": { "source_type": "PAPER_EXECUTION", "is_simulated": true, "provider": "paper",
    "delay_seconds": 0, "as_of": "2026-12-18T05:01:12.900Z", "freshness": "NOT_APPLICABLE" } }
```

**All charge amounts in this document are invented round numbers that illustrate arithmetic. They are not statutory or broker rates** (OQ-077).

A trade has two provenance objects because it combines two facts. `reference_quote` is the market data the fill was priced from, frozen as it was at that moment. The trade's own `provenance` describes the execution, which stays simulated (`PAPER_EXECUTION`) even if the quote were ever real. `net_cash_impact` is signed: negative when cash leaves the portfolio.

Instrument symbols and names in examples are placeholders, not real listings.

Candle arrays use short keys because series can be large; this is the only exception to descriptive field names. Provenance is listed once per source, and each candle's `src` names its source (§5.5).

## 5. REST endpoints

### 5.1 Health and meta (public)
| Method | Path | Description |
|---|---|---|
| GET | `/health` | Liveness: `{ "status": "ok" }` |
| GET | `/ready` | Whether the server can answer requests, and separately which features work. See below. |
| GET | `/api/v1/meta/capabilities` | Effective capabilities: supported intervals with `available_from` and maximum request span, depth levels, order types, `market_data_mode` (`SIMULATED` or `REAL`), `session_mode`, `demo_mode`, `minimum_app_version`. A provider set to `none` makes its features appear here as unavailable. |
| GET | `/api/v1/meta/disclosures` | Current disclosure texts and provider attributions ([COMPLIANCE_AND_DATA.md §2](COMPLIANCE_AND_DATA.md)) |

**Readiness (Confirmed, OQ-092).** `/ready` answers two different questions in separate fields:

```json
{ "status": "READY",
  "checks": [
    { "name": "PROVIDER_CONFIGURATION", "status": "OK" },
    { "name": "DATABASE",               "status": "OK" } ],
  "features": [
    { "name": "INSTRUMENTS",     "status": "UNAVAILABLE", "reason": "NOT_IMPLEMENTED" },
    { "name": "HISTORICAL_DATA", "status": "UNAVAILABLE", "reason": "NOT_IMPLEMENTED" },
    { "name": "LIVE_QUOTES",     "status": "UNAVAILABLE", "reason": "NOT_IMPLEMENTED" },
    { "name": "MARKET_DEPTH",    "status": "UNAVAILABLE", "reason": "NOT_IMPLEMENTED" },
    { "name": "TRADING",         "status": "UNAVAILABLE", "reason": "DEPENDENCY_UNAVAILABLE" } ] }
```

- **`status` and the HTTP code are about the server only.** `200` with `READY` means it can answer the endpoints it has. `503` with `NOT_READY` means it cannot, for example while shutting down or while the database is away. Both have this same body, so `/ready` does not use problem details.
- **`features` says what actually works.** Every feature is always listed. An unavailable feature does not change `status`. `READY` must never be read as "market data and trading work". In the example, every provider except the one for accounts is still a stub. Accounts are not in the list, because no feature consists of them alone.
- `/health` says only that the process responds. It stays `200` while the server stops and while the database is away.
- Both are sent with `Cache-Control: no-store`.
- `checks` grows with the server: `PROVIDER_CONFIGURATION` since Phase 2, `DATABASE` since Phase 3. Each is `OK` or `FAILED`, and a failed one gives `503`. The body does not say why; the log does.
- `DATABASE` is the result of a check every five seconds, not of the request, so it can be a few seconds old.
- The market-data hub is reported through `features`, not `checks`: accounts and history still work while live data is starting or down.
- Feature states and reasons are defined in [ARCHITECTURE.md §7.6](ARCHITECTURE.md#76-feature-availability-and-readiness).

### 5.2 Authentication
| Method | Path | Auth | Body → Response |
|---|---|---|---|
| POST | `/api/v1/auth/register` | — | `{email, password, display_name?, device_label?, adult_declaration, notice_version}` → `201 {user, tokens}`. Sends a verification email if the server can. |
| POST | `/api/v1/auth/verify-email` | Bearer | `{code: "042917"}` → `200 {user}` |
| POST | `/api/v1/auth/verify-email/resend` | Bearer | → `202 {resend_available_at}` |
| POST | `/api/v1/auth/login` | — | `{email, password, device_label?}` → `200 {user, tokens}`; creates a session |
| POST | `/api/v1/auth/refresh` | — | `{refresh_token}` → `200 {tokens}`; the old refresh token stops working |
| POST | `/api/v1/auth/logout` | Bearer | → `204`; revokes the current session |
| GET | `/api/v1/auth/sessions?limit=&cursor=` | Bearer | → `{data: [{id, device_label?, created_at, last_used_at, expires_at, is_current}], page}` (§3.4) |
| DELETE | `/api/v1/auth/sessions/{id}` | Bearer | → `204`; signs that device out |
| POST | `/api/v1/auth/password/forgot` | — | `{email}` → `202`, whether or not the email is registered |
| POST | `/api/v1/auth/password/reset` | — | `{email, code, new_password}` → `204`; revokes every session |
| GET | `/api/v1/me` | Bearer | → `{id, email, email_verified, display_name?, created_at}` |
| DELETE | `/api/v1/me` | Bearer | `{password}` (re-authentication) → `204`. Permanently deletes the user and all their data ([DATABASE_DESIGN.md §4.8](DATABASE_DESIGN.md#48-portfolio-reset-and-account-deletion)). |

`tokens = { "access_token": "…", "access_expires_at": "…", "refresh_token": "…", "refresh_expires_at": "…", "token_type": "Bearer" }`. Access tokens last 15 minutes. `refresh_expires_at` is 30 days ahead and moves forward with every successful refresh.

**Built so far:** `register` and `GET /me` in M4 of Phase 3; `login`, `refresh`, `logout` and `sessions` in M5; `verify-email`, `password/forgot` and `password/reset` in M6; `DELETE /me` in M7. `contracts/openapi.json` always describes exactly what exists.

**Fields of a registration (Confirmed 2026-12-29, M4-6)**

| Field | Rule |
|---|---|
| `email` | [ADR-0010](adr/0010-security-policy.md#email-addresses). Compared without its case, shown as entered. |
| `password` | The password policy below |
| `display_name` | Optional. 1–50 characters after NFC; no spaces at the ends, no control characters and none that turn the direction of the text. |
| `device_label` | Optional, also at a login. Same rules as `display_name` (M5-8). |
| `adult_declaration` | Must be `true`: the user declares to be 18 or older (OQ-044) |
| `notice_version` | Must be the current version of the notice (P3-D10), now the [draft](PRIVACY_NOTICE_DRAFT.md) `draft-4`. Anything else is `NOT_CURRENT`; the app must then show the new text and ask again, never just send the new version (M6-14). |

- **Order of the checks:** the limit of the IP before the body is read; the JSON; all fields together; the password hash; then one transaction that stores everything or nothing.
- **Never repeat a registration automatically (Confirmed, M4-10).** After `COMMIT_OUTCOME_UNKNOWN`, or without any answer, the user may or may not exist. The user decides to try again. `409` then usually means that the first attempt worked, but it proves nothing: somebody else may have registered the address. If it was the user, they can sign in.
- **`401` of `/me`:** `TOKEN_EXPIRED` for a genuine token that is too old; `UNAUTHENTICATED` for everything else, including a missing or repeated header and an unknown user.
- **Unverified email:** everything works except placing orders, which returns `403 EMAIL_NOT_VERIFIED`.
- **Codes** are six digits, sent as a string so that leading zeros survive (Confirmed, OQ-086). They expire after 10 minutes and work once. A user has 5 wrong attempts in 15 minutes and 20 in 24 hours for each purpose, and a new code does not reset them (Confirmed, OQ-100). All failures return the same `CODE_INVALID_OR_EXPIRED`. The full rules are in [ARCHITECTURE.md §9.2](ARCHITECTURE.md#92-email-codes).
- **Registration reveals** whether an email is already registered (`409`). This is accepted for clarity and limited by rate limiting (M4-1), but must be reviewed before a public release (OQ-107). Login and password reset do not reveal it.

**Login (Confirmed 2026-12-30).** A wrong password and an unknown address give the same `401 INVALID_CREDENTIALS`, with the same limits, delay and hash work. Equal timing is not claimed. Too many failures give `429`. A login ends no other session.

**Email codes and password reset (Confirmed 2026-12-30, M6-7 to M6-11, M6-15)**
- **`verify-email`:** `200` with the user. If the address is verified already, it is `200` whatever the code is, so the request may always be repeated.
- **Another code:** `409 EMAIL_ALREADY_VERIFIED` for a verified address; `429 CODE_RESEND_TOO_SOON` during the cooldown or beyond the limits of the user (§3.7, OQ-112). `resend_available_at` is the earliest time for the next one.
- **`password/forgot` answers before it looks the address up,** so neither the content nor the time of the answer depends on it. It is `202` also during the cooldown and for an unknown address, where nothing is sent. The app says: "If this address is registered, we have sent a code."
- **`password/reset`** replaces the password and ends every session, or changes nothing. It signs nobody in and does not verify the address. Access tokens that exist already work for up to 15 more minutes.
- **`422 CODE_INVALID_OR_EXPIRED` is always the same:** wrong, expired, used, replaced or for the other purpose, too many attempts, or an unknown address. A field that is malformed or a password against the policy is `VALIDATION_FAILED` and no attempt.
- **What a reset can reveal:** the answers are the same for known and unknown addresses while the database works. If it fails in the middle of a reset, `503` can appear where an unknown address gets `422`. Equal timing is not claimed.
- Verifying and resetting work without an email service, for codes that were sent before.

The first check that applies decides. The database is asked only in the last row.

| | Another code | `password/forgot` | `password/reset` |
|---|---|---|---|
| 1 | `401` for the token, `429` for the user | `429` for the IP, then `422` for the body | `429` for the IP, then `422` for the body |
| 2 | `503 EMAIL_UNAVAILABLE` | `503 EMAIL_UNAVAILABLE` | `503`, passwords are busy |
| 3 | `503`, too many emails at once | `503`, too many emails at once; otherwise **`202`** | – |
| 4 | `503`, `401` for an unknown user, `409`, `429 CODE_RESEND_TOO_SOON` or `202` | Not visible | `503`, `422 CODE_INVALID_OR_EXPIRED` or `204` |

Rules for every client:
1. **An email can be missing after any answer.** Always offer to request another code.
2. **After `EMAIL_UNAVAILABLE`,** `GET /me` shows whether a code is needed at all.
3. **After a reset with an unknown outcome** (`503 COMMIT_OUTCOME_UNKNOWN`, another `5xx` except the two other `503`, or no answer), sign in with the new password first. Only if that fails, ask for another code. `CODE_INVALID_OR_EXPIRED` after a repeated reset can mean that the first attempt worked.

**Refresh (Confirmed 2026-12-30, M5-1, M5-2, D1).** Two rules for every client; the reasons are in [ADR-0006](adr/0006-authentication-and-sessions.md#rules-for-clients):
1. **One refresh at a time** for each session. A used token that arrives again ends the session, also if one app sent two requests at once.
2. **After an unknown outcome, never send the old token again.**

| What the client receives | Was the token used up? | What the client does |
|---|---|---|
| `200` | Yes | Stores both new tokens before it uses them |
| `401` | It is worthless | Deletes both tokens; the user signs in |
| `429`, or `503 SERVICE_UNAVAILABLE` | No | May send the same token later, not before `Retry-After` |
| `503 COMMIT_OUTCOME_UNKNOWN` | **Unknown** | **Deletes both tokens; the user signs in** |
| No answer after the request was sent, or any other `5xx` | **Unknown** | The same |

In the last two cases the old session can stay in the list, where the user can end it.

**Sessions (Confirmed 2026-12-30, M5-4, M5-5, M5-9)**
- **Logout** ends the session of the access token and can be repeated. With an expired access token, the app refreshes first. It deletes its tokens in any case, also offline.
- **The list** shows the live sessions, newest login first by `(created_at, id)`, 50 on a page unless `limit` says otherwise. `device_label` is missing if none was given. `last_used_at` is the login or the last refresh, not the last request.
- A refresh does not move a session, so a session that existed at the start and stays live appears exactly once, however many pages there are. `is_current` marks the caller's own, wherever it is.
- **Ending a session:** an ID that is malformed, unknown or belongs to another user gives the same `404`. One that has ended already gives `204`. The own session may be ended, too.
- The list and ending need a caller whose own session is live, otherwise `401 UNAUTHENTICATED`. Logout does not, so that it can be repeated.

**Deleting the user (Confirmed 2026-12-31, M7-2 to M7-4).** `DELETE /me` needs a valid access token, a live session and the current password. It deletes the user and everything that belongs to them, or nothing. It cannot be undone. Other fields in the body are ignored, so it can never name another user.

The first check that applies decides:

| | Answer | Deleted? |
|---|---|---|
| 1 | `401 UNAUTHENTICATED` or `TOKEN_EXPIRED` for the token; `429` for the user | No |
| 2 | `415`, `413`, `408` or `400` for the body | No |
| 3 | `422 VALIDATION_FAILED` if the password is missing or too long. The other rules for new passwords do not apply. | No |
| 4 | `503 SERVICE_UNAVAILABLE` if the user cannot be read; `401 UNAUTHENTICATED` if they no longer exist | No, or already before |
| 5 | `429` after too many wrong passwords, those of logins included | No |
| 6 | `503 SERVICE_UNAVAILABLE` if too many passwords are being compared | No |
| 7 | `422 PASSWORD_INCORRECT`, also if the password was replaced meanwhile | No |
| 8 | `401 UNAUTHENTICATED` if the session has ended | No |
| 9 | `503 SERVICE_UNAVAILABLE` if the database or a lock was not available in time | No |
| 10 | `500 INTERNAL_ERROR` for stored data that does not fit together (a defect) | No |
| 11 | `503 COMMIT_OUTCOME_UNKNOWN` | **Unknown** |
| 12 | `204` | Yes |

Rules for every client:
1. After `204`, delete both tokens and all local data of this user. Other devices notice it at their next request or refresh.
2. **Never repeat a deletion automatically.** After an unknown outcome (`503 COMMIT_OUTCOME_UNKNOWN`, a `500`, or no answer), ask `GET /me`. `401 UNAUTHENTICATED` means that the user is gone. `200` means that they existed at that moment; the user decides whether to try again, which is safe. After `TOKEN_EXPIRED`, refresh first; if that gives `401`, sign in.
3. `PASSWORD_INCORRECT` does not end the session. Let the user enter the password again.

Password policy (Confirmed, OQ-100): 15–128 characters, not in a built-in list of obvious passwords and not the user's own email address; no composition rules. The list is no protection against leaked passwords ([ADR-0010](adr/0010-security-policy.md#passwords)). Registration creates the user, the virtual account, its first portfolio with the initial credit, the watchlist `Watchlist` and the first session in one transaction (Confirmed, P3-D4).

### 5.3 Instruments and companies
| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/instruments?q=&exchange=&type=&limit=&cursor=` | Search by symbol prefix, name substring or exact ISIN. Ranked: exact symbol > symbol prefix > name match. Returns `InstrumentSummary[]`. |
| GET | `/api/v1/instruments/{id}` | Detail: summary + tick size, lot size, series, sector, `company`, `security`, `other_listings[]` (same ISIN on other exchanges), `latest_quote` |
| GET | `/api/v1/securities/{id}` | `Security` with its listings |
| GET | `/api/v1/companies/{id}` | Company with `securities[]`, each with its `listings[]` |

### 5.4 Market overview and quotes
| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/market/status` | `MarketStatus[]` per exchange, including `demo_mode` |
| GET | `/api/v1/market/overview` | `{ status[], indices: IndexValue[], top_gainers[], top_losers[], most_active[] }` (each entry: instrument summary + quote); scoped to the Bullion universe |
| GET | `/api/v1/quotes?instrument_ids=a,b,c` | Batch snapshot (maximum 100 IDs) → `Quote[]` |
| GET | `/api/v1/instruments/{id}/quote` | Single snapshot |
| GET | `/api/v1/instruments/{id}/depth` | Depth snapshot (`DEPTH_NOT_AVAILABLE` if unsupported) |

Snapshots are for initial render and polling fallback; live updates come over the WebSocket.

### 5.5 Historical candles
`GET /api/v1/instruments/{id}/candles?interval=5m&from=2026-12-17T03:45:00Z&to=2026-12-18T10:00:00Z`

```json
{ "instrument_id": "…", "interval": "5m", "timezone_hint": "Asia/Kolkata",
  "session_mode": "EXCHANGE", "available_from": "2026-11-05T03:45:00Z",
  "market_data_mode": "SIMULATED",
  "sources": [
    { "id": "s1", "provenance": { "source_type": "SYNTHETIC_HISTORICAL", "is_simulated": true, "provider": "bullion-simulator", "delay_seconds": 0, "as_of": "…", "freshness": "NOT_APPLICABLE" } },
    { "id": "s2", "provenance": { "source_type": "SIMULATED_LIVE", "is_simulated": true, "provider": "bullion-simulator", "delay_seconds": 0, "as_of": "…", "freshness": "FRESH" } } ],
  "candles": [
    { "t": "…", "o": "…", "h": "…", "l": "…", "c": "…", "v": 18230, "complete": true, "src": "s1" },
    { "t": "…", "o": "…", "h": "…", "l": "…", "c": "…", "v": 4100, "complete": false, "src": "s2" } ] }
```

**Provenance with several sources**
- `sources[]` lists every distinct source in the response, and **every** candle names exactly one through `src`. Clients use the same logic whether there is one source or several.
- Completed simulator candles are `SYNTHETIC_HISTORICAL`; only the in-progress candle is `SIMULATED_LIVE`. That pair is the normal case.
- Every source in a response is of the kind given by `market_data_mode`: all simulated or all real. Real and simulated candles never appear together, because the data-mode policy allows only one kind per deployment ([ARCHITECTURE.md §7.5](ARCHITECTURE.md#75-data-mode-policy)).

**Intervals, history and limits** (Proposed, OQ-024)

| Interval | Built from | History available | Maximum span per request |
|---|---|---|---|
| `1m` | Stored | Last 30 trading days | 7 days |
| `5m`, `15m`, `1h` | Aggregated from `1m` | Last 30 trading days | 30 days |
| `1d` | Stored | 2 years at first run, growing after that | 2 years (732 days) |

- Limits are calendar days. A longer span returns `422 RANGE_TOO_LARGE`; older history is fetched with further requests.
- A valid range that starts before `available_from` returns the candles that exist. It is not an error and nothing is invented to fill the gap.
- A licensed provider may offer different limits. Clients read them from `meta/capabilities`.

**Which candles exist**

| | `session_mode: EXCHANGE` | `session_mode: DEMO_24H` |
|---|---|---|
| Trading day | 09:15–15:30 IST on exchange trading days | 00:00–24:00 IST, every calendar day |
| Buckets returned | Only those inside the trading day; closed periods are absent, not filled | All 24 hours, including nights, weekends and holidays |
| Bucket alignment | From 09:15 IST; the last `1h` bucket is 15:15–15:30 | From 00:00 IST |

A server runs in one mode, and all its history was generated in that mode, so one response never contains both. The rule is the same in each: candles are returned for the mode's trading day and nothing else.

### 5.6 Watchlists
The rules are Confirmed (OQ-019, OQ-099, OQ-103). The endpoints, their fields and status codes are Proposed and arrive in Phase 7.

- At most 10 lists per user and 50 securities per list.
- An entry is the listing that the user selected, on NSE or BSE, and carries its security. `instrument_id` names the listing; the server finds the security itself and never takes it from the client.
- A list never contains the same security twice, not even through its other listing. Different lists may.
- Exactly one list is the default. The user can make any of their lists the default, and can rename it.
- The default list can be deleted if another list exists. The first remaining list in the saved display order then becomes the default automatically; the app shows no selection dialog and refetches the lists. The last remaining list cannot be deleted.
- Deleting a list deletes no security and no holding.

| Method | Path | Body / notes |
|---|---|---|
| GET | `/api/v1/watchlists` | Lists with `is_default` and their items (`instrument` summaries with exchange and security, positions) |
| POST | `/api/v1/watchlists` | `{name}` → `201` |
| PATCH | `/api/v1/watchlists/{id}` | `{name?, position?, is_default?}`. `is_default: true` makes this list the default and ends that of the previous one; `false` is refused with `422 VALIDATION_FAILED`, because there must always be a default. |
| DELETE | `/api/v1/watchlists/{id}` | `204`; `409 CONFLICT` for the last remaining list |
| POST | `/api/v1/watchlists/{id}/items` | `{instrument_id}` → `201`; `200` if this listing is already in the list; `409 CONFLICT` if the list has the same security through another listing. To change the exchange, remove the entry and add the other listing. |
| DELETE | `/api/v1/watchlists/{id}/items/{instrument_id}` | `204` |
| PUT | `/api/v1/watchlists/{id}/items/order` | `{instrument_ids: [...]}`, the full new order |

### 5.7 Account, portfolio reset and Portfolio History

These endpoints, and §5.8 to §5.10, refer to the **active** portfolio unless a request names an archived one, as described under Portfolio History below.

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/account` | `{ id, kind: "PAPER", currency: "INR", portfolio_id, portfolio_version, portfolio_started_at, initial_capital, cash_balance, invested_value, current_value, total_value, realized_pnl_gross, realized_pnl_net, charges_total, as_of, valuation_provenance }` |
| GET | `/api/v1/account/ledger?limit=&cursor=&from=&to=` | Ledger entries `{id, entry_type, amount, balance_after, trade_id, description, created_at}` |
| POST | `/api/v1/account/reset` | `{portfolio_id}` → `201` with the same body as `GET /account`, for the new portfolio |

**Reset** archives the active portfolio and starts a new one with ₹10,00,000, no holdings, no orders or trades, and zero P&L. Watchlists and app preferences do not change.
- `portfolio_id` must be the active portfolio. Otherwise nothing happens and `409 PORTFOLIO_NOT_ACTIVE` is returned. A client that gets this after a retry should fetch `GET /account`: the first request may have succeeded.
- The old portfolio moves to Portfolio History. The app must say so before the user confirms, and must not suggest that the data is erased.
- The user's other devices receive an `account_event` (§7.3).

**Portfolio History (Confirmed, OQ-087; endpoint design Proposed).** Read-only access to archived portfolios.

| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/portfolios?status=ARCHIVED&limit=&cursor=` | `[{id, status, started_at, archived_at, initial_capital, cash_balance, closing_holdings_value, closing_total_value, total_pnl_gross, total_pnl_net, charges_total}]`, newest first |

- These existing endpoints accept an optional `portfolio_id` to read one archived portfolio: `GET /account/ledger`, `/holdings`, `/portfolio/summary`, `/orders` and `/trades`. Without it they return the active portfolio only, so archived records never appear in the normal lists.
- `GET /orders/{id}` finds an order in any of the caller's portfolios; `portfolio_id` in the response shows which.
- An archived portfolio is valued at the prices recorded when it was archived, with their provenance. Its figures do not change, and day P&L is `null`.
- No endpoint can modify an archived portfolio. Naming one in `POST /orders` or `POST /account/reset` returns `409 PORTFOLIO_NOT_ACTIVE`. Another user's portfolio returns `404`.

### 5.8 Holdings and portfolio
| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/holdings?include_closed=false` | `Holding[]`, one per security |
| GET | `/api/v1/portfolio/summary` | Totals of the measures defined below: invested, current value, unrealised, realised, total and day P&L (each gross and net), charges, cash, total value, `as_of`, `is_complete`, valuation provenance |

```json
// Holding, using the closing figures of the worked example below
{ "security_id": "…", "isin": "INE000A01010", "company_id": "…", "display_name": "Example Industries Ltd",
  "quantity": 80, "average_cost": "103.5000", "invested_value": "8280.00", "open_buy_charges": "10.67",
  "valuation_instrument": { "id": "…", "exchange": "NSE", "symbol": "EXAMPLE" },
  "listings": [ { "instrument_id": "…", "exchange": "NSE", "symbol": "EXAMPLE", "is_tradable": true },
                { "instrument_id": "…", "exchange": "BSE", "symbol": "EXAMPLE", "is_tradable": true } ],
  "ltp": "113.00", "prev_close": "110.00", "current_value": "9040.00",
  "unrealized_pnl_gross": "760.00", "unrealized_pnl_net": "749.33", "unrealized_pnl_pct": "9.18",
  "realized_pnl_gross": "1060.00", "realized_pnl_net": "1030.67",
  "day_pnl_gross": "620.00", "day_pnl_net": "600.00", "quote_provenance": { … } }
```

A holding has no single exchange. `listings[]` tells the app where the security can be sold, and the user picks one when placing the order. `valuation_instrument` is the primary listing, which supplies the price.

#### 5.8.1 Definitions

All values are per security; portfolio totals are sums over securities. "Charges" means all seven components.

**Buying** `q` shares at price `p` adds `q × p` to the **cost basis** and the trade's charges to a separate pool, **open buy charges**.

| Measure | Formula | In simple terms |
|---|---|---|
| Average cost (WAC) | cost basis ÷ quantity held | Average price paid for the shares still held. Excludes charges. |
| Cost removed by a sale | cost basis × quantity sold ÷ quantity held before the sale | The sold shares take their proportional cost with them, so the average is unchanged. |
| Buy charges released by a sale | open buy charges × quantity sold ÷ quantity held before the sale | They take their share of the purchase charges too. |
| Realised P&L, gross | sale value − cost removed | Profit on shares sold, before charges. |
| Realised P&L, net | gross − buy charges released − this sale's charges | Profit on shares sold, after charges on both sides. |
| Unrealised P&L, gross | quantity × LTP − cost basis | Paper profit on shares still held. |
| Unrealised P&L, net | gross − open buy charges | The same, after the charges paid to buy them. |
| Total P&L, gross / net | realised + unrealised, both gross or both net | Everything made or lost so far. |

- **No double counting.** A sale moves cost and charges out of the pools, so each share, and each rupee of charge, is counted in either realised or unrealised P&L, never both. Average cost excludes charges; charges are subtracted only in the net figures.
- **Future selling charges are not estimated.** Net unrealised P&L covers charges already paid, not those of a sale that has not happened.
- **Percentages:** `unrealized_pnl_pct` = gross unrealised P&L ÷ cost basis × 100.
- **Rounding:** released cost and charges are rounded once to whole paise when a sale happens; selling the last share releases whatever remains ([DATABASE_DESIGN.md §2.3](DATABASE_DESIGN.md#23-rounding-rules)).

**Check that must always hold,** for each portfolio: net total P&L = cash balance + current value − initial capital.

#### 5.8.2 Day P&L

Day P&L answers "how much did today change my position?" It compares the position now with its value at the previous close, then adjusts for today's purchases and sales:

> **Day P&L, gross** = (quantity now × LTP) + (value of today's sales) − (value of today's purchases) − (quantity at start of day × previous close)
>
> **Day P&L, net** = gross − all charges on today's trades

- **Quantity at start of day** = quantity now − bought today + sold today.
- **Previous close** is the close of the last completed trading day before the one being measured, on the **primary listing**, the same listing that supplies the LTP. It applies only to shares held at the start of the day. Shares bought today count from their purchase price.
- **Today** is the current trading date. After the close, and on non-trading days, the last completed session's figure stays visible until the next session opens. In demo mode the trading date is the IST calendar date and the previous close is the last price before midnight IST.
- A security sold completely today still has day P&L. It is included in the summary even though `GET /holdings` hides it by default.
- Day P&L is a **separate view** of total P&L over one day. It already covers both realised and unrealised changes, so it must never be added to them. Added up over every day since the first purchase, daily figures equal total P&L, provided the primary listing has not changed.
- Buying or selling on a non-primary listing at a slightly different price shows up at once as a small day P&L. That is a real effect of the price paid.

If the primary listing has no fresh quote, its last price is used and flagged `STALE`. If it has no price at all, that holding's value and P&L fields are `null`, and the summary sets `is_complete: false` rather than counting it as zero.

#### 5.8.3 Worked example

One security, listed on both exchanges, primary listing NSE. Charges are invented numbers.

| Step | Quantity | Cost basis | Average | Open buy charges | Realised gross | Realised net |
|---|---:|---:|---:|---:|---:|---:|
| **Day 1:** buy 100 @ 100.00 on NSE, charges 12.00 | 100 | 10,000.00 | 100.00 | 12.00 | – | – |
| Buy 50 @ 106.00 on NSE, charges 8.00 | 150 | 15,300.00 | 102.00 | 20.00 | – | – |
| *Day 1 closes at 110.00* | | | | | | |
| **Day 2:** sell 60 @ 112.00 on **BSE**, charges 9.00 | 90 | 9,180.00 | 102.00 | 12.00 | 600.00 | 583.00 |
| Buy 30 @ 108.00 on NSE, charges 4.00 | 120 | 12,420.00 | 103.50 | 16.00 | – | – |
| Sell 40 @ 115.00 on NSE, charges 7.00 | 80 | 8,280.00 | 103.50 | 10.67 | 460.00 | 447.67 |
| *Day 2 LTP 113.00* | | | | | | |

- **First sale:** 60 of 150 shares remove 15,300 × 60/150 = 6,120.00 of cost and 20 × 60/150 = 8.00 of buy charges. Gross = 6,720 − 6,120 = 600.00. Net = 600 − 8 − 9 = 583.00.
- **Second sale:** 40 of 120 shares remove 4,140.00 of cost and 5.33 of buy charges. Gross = 4,600 − 4,140 = 460.00. Net = 460 − 5.33 − 7 = 447.67.
- **Realised:** gross 1,060.00; net 1,030.67.
- **Unrealised:** gross = 80 × 113 − 8,280 = 760.00; net = 760 − 10.67 = 749.33.
- **Total:** gross 1,820.00; net 1,780.00. The difference is 40.00, exactly the charges paid (12 + 8 + 9 + 4 + 7).
- **Day 2 P&L:** gross = 80 × 113 + (6,720 + 4,600) − 3,240 − 150 × 110 = 620.00. Net = 620 − (9 + 4 + 7) = 600.00.
- **Day 1 P&L:** gross = 150 × 110 − 15,300 = 1,200.00; net = 1,180.00. Days 1 and 2 add up to 1,820.00 gross and 1,780.00 net, matching the totals.
- **Cash check:** cash moved by −7,260.00 in all; −7,260 + current value 9,040 = 1,780.00.

These formulas, this example and the check in §5.8.1 must be covered by automated tests in Phase 7.

### 5.9 Orders
**Preview** — `POST /api/v1/orders/preview` (no side effects):
```json
{ "instrument_id": "…", "side": "BUY", "order_type": "MARKET", "quantity": 10 }
→ { "reference_price": "2450.05", "estimated_value": "24500.50", "estimated_charges": { /* Charges */ },
    "estimated_net_cash_impact": "…", "available_cash": "…", "can_place": true, "blocking_reasons": [], "quote_provenance": { … } }
```

**Place** — `POST /api/v1/orders`, header `Idempotency-Key: <uuid>`:
```json
{ "portfolio_id": "…", "instrument_id": "…", "side": "BUY", "order_type": "MARKET", "product_type": "DELIVERY", "quantity": 10 }
```
`instrument_id` is the listing the user chose, so it decides the exchange. `portfolio_id` is the portfolio the device was showing.

Responses:
- `201` + `Order` (status `FILLED` or `REJECTED`) on first processing.
- `200` + the original `Order` on an idempotent replay (header `Idempotent-Replayed: true`).
- `422 IDEMPOTENCY_KEY_REUSED` if the key was used with a different body.
- `403 EMAIL_NOT_VERIFIED` if the user has not verified their email (no order created).
- `409 PORTFOLIO_NOT_ACTIVE` if the portfolio has been reset since (no order created). A replay of an order placed before the reset still returns that order, because the key is checked first.
- `4xx` validation errors (no order created).

```json
// Order
{ "id": "…", "client_order_id": "…", "portfolio_id": "…", "instrument_id": "…", "side": "BUY", "order_type": "MARKET",
  "product_type": "DELIVERY", "quantity": 10, "status": "FILLED", "filled_quantity": 10,
  "average_fill_price": "2450.05", "rejection_code": null, "rejection_message": null,
  "exchange": "NSE", "security_id": "…", "isin": "INE000A01010",
  "created_at": "…", "updated_at": "…", "provenance": { "source_type": "PAPER_EXECUTION", … },
  "trades": [ { /* full Trade, §4: price, reference_quote, charges, provenance */ } ] }
```
`instrument_id` and `exchange` say where the order was placed; `security_id` says which holding it affects. A sell is accepted on any tradable listing of a held security.

**Rejection codes** (`rejection_code`; the first eight are Confirmed, OQ-094): `MARKET_CLOSED`, `INSTRUMENT_NOT_TRADABLE`, `INVALID_QUANTITY`, `QUOTE_UNAVAILABLE` (including no price on the needed side), `QUOTE_STALE`, `INSUFFICIENT_FUNDS`, `INSUFFICIENT_HOLDINGS`, `EXECUTION_PROVIDER_ERROR`. `PRICE_BAND_BREACH` is reserved and not implemented.
- **`INVALID_QUANTITY`** means the quantity is not a multiple of the lot size. A quantity of zero or less is a request error (`422 VALIDATION_FAILED`) and creates no order.
- **`EXECUTION_PROVIDER_ERROR`** means the provider definitely did not execute the order. If the outcome is unknown, for example after a timeout, the order must not be rejected automatically, because a rejection is final.

**Status / list**
| Method | Path | Description |
|---|---|---|
| GET | `/api/v1/orders/{id}` | One order with its trades and `events[]` (status history) |
| GET | `/api/v1/orders?status=&instrument_id=&from=&to=&limit=&cursor=` | Paginated, newest first |

Cancellation and modification endpoints are not part of the MVP (market orders are terminal immediately).

### 5.10 Trades
`GET /api/v1/trades?instrument_id=&security_id=&company_id=&exchange=&side=&from=&to=&limit=&cursor=`

Returns `Trade[]` (§4), newest first. Every trade includes its gross value, seven charges, net cash impact, `reference_quote` and execution `provenance`. Filtering by `security_id` returns activity on all exchanges. For a sale, the realised figures are those fixed when it executed, for example the first sale in §5.8.3:

```json
{ "side": "SELL", "exchange": "BSE", "quantity": 60, "price": "112.00", "gross_value": "6720.00",
  "charges": { "total": "9.00", … }, "net_cash_impact": "6711.00",
  "realized_pnl_gross": "600.00", "realized_pnl_net": "583.00", … }
```

## 6. Behavioural rules

1. **Ownership:** `GET /orders/{id}` for another user's order returns `404`.
2. **Freshness:** quotes in REST responses carry `freshness`; the backend never substitutes data from a different source, and never combines real and simulated data.
3. **Market closed:** quote endpoints keep working (last close) and `market/status` shows `CLOSED`; prices do not change, including on exchange holidays; order placement returns `REJECTED / MARKET_CLOSED` unless demo mode is on.
4. **Demo mode:** `meta/capabilities.demo_mode = true` and `MarketStatus.demo_mode = true`; the app must show a persistent banner. Candles then cover all 24 hours (§5.5).
5. **Idempotency:** a key is stored on its order, so it lasts as long as the order does. Concurrent requests with the same key produce one order: the later one waits, then gets the stored result. A request that failed with `5xx` should be retried with the same key ([ARCHITECTURE.md §11.4](ARCHITECTURE.md#114-idempotency-mvp-required)).
6. **Consistency:** a successful `POST /orders` response reflects committed state; a subsequent `GET /account` includes its effects.
7. **Order rejections are persisted:** a business rejection is a recorded order, which is what makes idempotent retries and the order history consistent.
8. **Several devices:** all state is on the server, so every device signed in to an account sees the same portfolio, orders and watchlists after refetching.

## 7. WebSocket API

### 7.1 Connection
- Endpoint: `wss://<host>/api/v1/ws`; JSON text frames; one connection per app instance, so a user with two devices has two.
- The first client frame must be `auth` within 10 s, or the server closes with `4001`.
- The server sends protocol-level WebSocket pings every 20 s; the connection closes if no pong arrives within 20 s. Application-level `ping`/`pong` frames are also supported for clients whose stack hides control frames.

### 7.2 Client → server frames
```json
{ "type": "auth", "access_token": "…" }
{ "type": "subscribe",   "id": "c-17", "subscriptions": [ { "channel": "quote", "instrument_id": "…" }, { "channel": "depth", "instrument_id": "…" } ] }
{ "type": "unsubscribe", "id": "c-18", "subscriptions": [ { "channel": "depth", "instrument_id": "…" } ] }
{ "type": "ping", "id": "c-19" }
```
Channels (MVP): `quote`, `depth`, `index` (index values), `market_status` (no `instrument_id`). `account_event` frames need no subscription.

### 7.3 Server → client frames
```json
{ "type": "welcome", "protocol_version": 1, "server_time": "…", "heartbeat_interval_s": 20, "demo_mode": false }
{ "type": "auth_ok", "user_id": "…", "expires_at": "…" }
{ "type": "ack", "id": "c-17", "accepted": 2, "rejected": [] }
{ "type": "snapshot", "channel": "quote", "instrument_id": "…", "seq": 88123, "data": { /* Quote */ } }
{ "type": "update",   "channel": "quote", "instrument_id": "…", "seq": 88124, "data": { /* Quote */ } }
{ "type": "status", "provider_status": "DEGRADED", "channel": "quote", "message_code": "PROVIDER_STALE" }
{ "type": "market_status", "data": [ /* MarketStatus */ ] }
{ "type": "account_event", "event": "PORTFOLIO_CHANGED", "portfolio_id": "…", "portfolio_version": 42 }
{ "type": "error", "id": "c-17", "code": "SUBSCRIPTION_LIMIT", "detail": "…" }
{ "type": "pong", "id": "c-19" }
```
- `update` frames carry the **full** current quote or depth (not deltas). At these sizes full state is cheap, and it makes conflation and gap recovery trivial.
- `seq` is per `(channel, instrument_id)`, monotonically increasing and assigned by the hub.
- `account_event` is sent to all of the user's connections after a commit. `event` is `PORTFOLIO_CHANGED`, `PORTFOLIO_RESET` or `WATCHLISTS_CHANGED`; the portfolio fields are null for the last. It carries no balances: the app refetches over REST. It is not replayed after a disconnection, so the app also refetches when it reconnects.
- Clients ignore unknown frame types and unknown fields, so the server can add them without breaking installed apps. Removing or changing one requires a new `protocol_version`.
- A malformed or unknown **client** frame gets an `error` frame with code `INVALID_MESSAGE`. The connection stays open and existing subscriptions are unaffected.

### 7.4 Subscription lifecycle

```mermaid
sequenceDiagram
    participant C as Client
    participant S as Server
    C->>S: connect
    S-->>C: welcome
    C->>S: auth
    S-->>C: auth_ok
    C->>S: subscribe [quote X, depth X]
    S-->>C: ack
    S-->>C: snapshot quote X (seq 100)
    S-->>C: snapshot depth X (seq 40)
    loop live
        S-->>C: update quote X (seq 101, 102, ...)
    end
    Note over C: gap (seq 105 after 103): re-subscribe only if every update matters
    C->>S: subscribe [quote X]
    S-->>C: snapshot quote X (seq 106)
    Note over C,S: connection drops
    C->>S: reconnect (backoff 1s, 2s, 4s… max 30s, jitter)
    S-->>C: welcome
    C->>S: auth, then re-subscribe all
    S-->>C: snapshots, then updates
```

### 7.5 Resynchronisation rules
1. A snapshot always follows a successful subscribe, including a re-subscribe to an existing subscription.
2. After any reconnect the client discards its local `seq` state and relies on new snapshots.
3. Sequence gaps can occur legitimately because of server-side conflation. **Conflation is the reason clients treat updates as full state:** a gap is harmless for `quote` and `depth`, and the client may simply accept the newer frame. A re-subscribe is required only if the client keeps derived state that needs every update (for example, a client-side aggregation). The rule is kept explicit so behaviour is defined either way.
4. Live chart candles are rebuilt from quotes on the client after a reconnect by re-fetching the latest candles over REST.

### 7.6 Limits and close codes
| Limit | Value (Proposed) |
|---|---|
| Subscriptions per connection | 100 |
| Inbound frames | 20/s |
| Inbound frame size | 16 KiB |

| Close code | Meaning |
|---|---|
| 1000 | Normal |
| 1001 | Server going away (deploy); client reconnects |
| 4001 | Authentication required or failed |
| 4003 | Token expired and not refreshed (client refreshes, then reconnects) |
| 4005 | Session revoked (logout, password reset, token reuse, account deletion); the client must sign in again |
| 4008 | Slow consumer evicted |
| 4029 | Inbound rate limit exceeded |

Token expiry: the server warns with `{ "type": "auth_expiring", "expires_at": "…" }` 60 s before expiry; the client sends a fresh `auth` frame without reconnecting.

### 7.7 Contract tests

**Confirmed (OQ-062):** the message contract is explicit and covered by automated tests. They are written in Phase 6 on the backend and in Phase 8 in the app; none exist yet.

Both sides test against **one shared set of example messages** in `contracts/`, valid and invalid. The Rust tests check that the server produces and accepts them, and the TypeScript tests check that the app parses and rejects them. A change made on one side only therefore fails CI.

| Area | What must be tested |
|---|---|
| Structure | Every frame type in §7.2 and §7.3 matches the schema |
| Fields | Required fields are present and types are correct; prices are strings and quantities integers; provenance is on every quote, depth and index frame |
| Valid messages | Accepted, including ones with unknown extra fields |
| Invalid messages | Missing field, wrong type, unknown type, bad JSON, oversized frame: rejected as defined, without a crash or a lost connection where it should stay open |
| Price updates | A snapshot is applied first; a newer `seq` replaces state; an older or duplicate `seq` is ignored |
| Several instruments | Interleaved updates reach the right instrument; each keeps its own `seq`; unsubscribing from one leaves the others running |
| Disconnection | Detected through missing pongs as well as a clean close; prices on screen are marked stale; the backoff schedule is followed |
| Reconnection | Authenticate, re-subscribe, receive new snapshots, discard old `seq` state, refetch the portfolio; an expired token is refreshed once |

**Manual testing on a real Android device is an additional step,** not a replacement: switching between Wi-Fi and mobile data, airplane mode, app in the background, screen lock and long idle periods.

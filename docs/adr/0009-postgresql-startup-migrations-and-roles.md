# ADR-0009: PostgreSQL startup, migrations and roles

| | |
|---|---|
| **Status** | Accepted by the project owner on 2026-12-27 (P3-D1, P3-D2, P3-D6, P3-D7). The details below were settled on the same day with the plan of M1 of Phase 3 (M1-1 to M1-10, [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m1)). Implemented in M1; rights for the account tables added in M2, for registration in M4, for sessions in M5 (M5-7), for codes in M6 (M6-4); the right to call five [functions](#functions) in M7 (M7-7). M4 also replaced the single pool by the [connections](#connections) below (M4-4). |
| **Date** | 2026-12-27; functions and the clock of PostgreSQL 2026-12-31 (M7-7, M7-11) |
| **Related** | [ADR-0003](0003-postgresql-database.md) · [ADR-0008](0008-unit-of-work-and-account-lock.md) · [ARCHITECTURE §7.3, §7.5](../ARCHITECTURE.md#73-startup-validation) · [DATABASE_DESIGN §7](../DATABASE_DESIGN.md#7-migrations) |

## Context
Phase 3 connects the backend to PostgreSQL for the first time. Until now the server starts without any setting and without a database. Four questions follow: what happens without a database, who changes the schema, which rights the running server has, and how the data-mode policy learns the mode of the stored data before it approves the providers.

## Decision
- **No start without a database (P3-D1).** If PostgreSQL is unavailable at startup, the server reports it and ends with exit code 1. If the database is lost later, the process keeps running, `/health` stays `200`, and `/ready` answers `503` with a failed database check.
- **Migrations are a separate, explicit command (P3-D2).** The server never applies them. It compares the schema with the one it was built for and refuses to start unless both match exactly, in number and content. A newer schema is refused too, because an older server cannot know whether its queries still fit.
- **Two database roles (P3-D6).** The migration role owns the schema. The application role can neither change the schema nor update or delete ledger entries. The server never receives the credentials of the migration role. See [Roles](#roles).
- **The data mode is stored in Phase 3 (P3-D7).** It is read before the providers are approved and passed to the existing policy, which refuses a different mode ([ARCHITECTURE §7.5](../ARCHITECTURE.md#75-data-mode-policy)). A new database has no mode; it is recorded once, after the policy has accepted the providers, and never changed.

**Order at startup:** read the settings → connect → check the schema → read the recorded mode → make the adapters → approve them → record the mode if there was none → open the address. Any failure stops the start before anything is served.

The composition root connects to the database. Provider adapters still perform no I/O in their constructors, and `ApprovedProviders` stays the only way to use them.

## Details

### Connection
- Port, name and password are separate settings (`DATABASE_PORT`, `DATABASE_NAME`, `DATABASE_PASSWORD`). The role is fixed in the code. `DATABASE_URL` belongs to the tools of SQLx, and the programs ignore it.
- SQLx fills whatever it is not told from variables such as `PGHOST`, or from a password file. Bullion sets each of these options itself and refuses to start if `PGOPTIONS` is set.
- **Security boundary.** The connection is not encrypted. PostgreSQL is published on `127.0.0.1` only, and the programs connect only to `127.0.0.1`; no setting changes that. This keeps the port away from other machines. It does not protect the traffic from software on the same computer, and between the published port and the container it passes through the virtual network of Docker, also unencrypted. That is accepted for local development and CI. **Remote database connections are not supported** until TLS and production hosting are designed (OQ-083).

### Connections
**Confirmed 2026-12-29 (M4-4).** One pool for everything let a few slow requests stop `/me` and make `/ready` report a lost database. The server now has three separate parts. Each logs in as `bullion_app` with the same options, and none can borrow a connection from another.

| Part | At most | Used by | If none is free |
|---|---|---|---|
| Transactions | 6 | Registration, login, refresh, logout, ending a session, every use of an email code, the deletion of a user, each batch of the clean-up (one at a time); account locks of orders and resets from Phase 7 | Refused after 3 s |
| Reads | 4 | `/me`, the user of a login or a deletion, the session list, balances, the checks at startup | Refused after 3 s |
| Check | 1, not a pool | Only the check behind `/ready` | – |

- **At most 11 connections** in total. PostgreSQL accepts 100.
- **A read has 5 seconds,** except the reading of balances, which keeps its limit of 12 seconds (M2-8). A read that takes longer, or whose caller has gone, closes its connection instead of returning it, so its place is free again at once.
- **The check keeps the connection that proved the access at startup.** If it does not answer within 2 seconds, it is dropped, and the next check opens a new one. A pool of one did not recover in a test: SQLx tests a returned connection without a time limit, so a silent line kept the only place.
- **PostgreSQL can list more than 11 for a moment.** It notices a closed connection only when its statement ends, at the latest after its limit of 10 seconds. Replacing all 4 reads after 5 seconds can thus leave up to 4 more.

> **Known limitation: silent lines.** If a line stops answering without being closed, a *transaction* on it keeps its place until its own limits end it, and the untimed test of SQLx can keep it longer. The same can happen to a read if the line goes silent in the instant after its answer. This is unlikely on `127.0.0.1`. **It must be solved before the database moves to another machine** (OQ-083).

### Migrations
- The command is `migrate`, a second program of the `server` crate, with the migrations built in. It needs only `MIGRATION_DATABASE_PASSWORD`. Repeating it changes nothing.
- Each migration runs in one transaction with its entry in `_sqlx_migrations`, so a failed one leaves nothing behind. Parallel runs wait for each other; after ten seconds without the lock, a run gives up.
- There are no down migrations. A mistake is corrected by a new migration.

### Roles

| Role | Used by | Rights |
|---|---|---|
| `bullion_migrator` | `migrate`; the tests | Owns the database and every table. `CREATEDB` only locally and in CI, because every test gets its own database. |
| `bullion_app` | `server` | Only what a migration grants by name; see the next table. |

| Table | Rights of `bullion_app` |
|---|---|
| `_sqlx_migrations` | `SELECT` |
| `market_data_mode` | `SELECT`, `INSERT` |
| `users` | `INSERT`, and `SELECT` of `id`, `email`, `email_verified_at`, `display_name`, `created_at` and, since M5, `password_hash` only. Since M6, `UPDATE` of `email_verified_at` and `password_hash` only. |
| `auth_sessions` | `INSERT`; `SELECT` of all columns but `revoke_reason`; `UPDATE` of `last_used_at`, `expires_at`, `revoked_at` and `revoke_reason`. Not of the owner, the label or the time of login. |
| `refresh_tokens` | `INSERT`; `SELECT` of `session_id`, `token_hash` and `used_at`; `UPDATE` of `used_at` only |
| `email_codes` | `INSERT`; `SELECT` of all columns; `UPDATE` of `ended_at` only |
| `wrong_email_codes` | `INSERT`; `SELECT` of `user_id`, `purpose` and `attempted_at` |
| `watchlists`, `audit_log` | `INSERT` only |
| `accounts` | `SELECT`, `INSERT`, and `UPDATE` of `account_kind` only |
| `portfolios` | `SELECT`, `INSERT`, and `UPDATE` of `status`, the balances and totals, `version` and `archived_at`. Not of the owner, the capital or the creation time. |
| `cash_ledger_entries` | `SELECT`, `INSERT` |

- **Why `accounts` has an `UPDATE` right (M2-6).** `SELECT … FOR UPDATE` needs one. `account_kind` permits a single value, so the server can lock an account but change nothing in it.
- **Why some tables have only `INSERT` (M4-5).** Registration creates these records, and nothing reads or changes them yet.
- **Sessions, column by column (M5-7).** The server can compare a password hash, and since M6 replace it, which only a password reset does. It can extend and end a session, but not delete it itself or give it to another user. It can mark a refresh token as used, but not replace it. Only `CredentialReader` and, since M7, `OwnCredentialReader` return the hash ([ADR-0008](0008-unit-of-work-and-account-lock.md#the-transaction-of-a-refresh)).
- **Codes (M6-4).** The server can neither change nor delete an attempt, nor delete a code or change when it was sent. Since M7 it can start the removal of old ones, whose conditions it cannot change. A mistake in the application therefore cannot lift a limit. The right to change `users` also serves to lock a user.
- Neither is a superuser or may create roles. Other roles without a grant (`PUBLIC`) cannot connect to the database.
- Every migration that creates a table grants the rights to it. A test compares the complete list of rights in PostgreSQL with a written one, so a forgotten or an additional right is noticed.
- `npm run db:roles` creates both, locally and in CI. It can be repeated, also with a database that already has data, and changes the passwords to those in `.env`.

### Functions
**Confirmed 2026-12-31 (M7-7, M7-11).** Since M7, `bullion_app` may call five functions of migration 0007, and still cannot delete a single row itself:

| Function | Does |
|---|---|
| `delete_user(…)` | Deletes one whole user, or nothing ([ADR-0007](0007-portfolio-reset-and-account-deletion.md#the-deletion-as-built-in-m7)) |
| `clean_up_refresh_tokens()`, `clean_up_sessions()`, `clean_up_email_codes()`, `clean_up_wrong_email_codes()` | Remove at most 500 old records each ([ADR-0010](0010-security-policy.md#removing-old-records)) |

- They belong to `bullion_migrator` and run with its rights (`SECURITY DEFINER`), with the fixed `search_path` `pg_catalog, pg_temp`. `PUBLIC` may not call them. Tests check all of this.
- **They protect against a mistake of the server, not against somebody who controls it.** Such a person can read hashes and sessions, and so delete any user.

**The clock of PostgreSQL decides what is old.** This is the one exception to the rule that only the `Clock` adapter reads the time. The server can pass no time, so no mistake in it can make a record look older. The times in the rows come from the clock of the server, so the difference between both clocks counts:

| Clock of PostgreSQL | Effect |
|---|---|
| Behind | Records only stay longer |
| Ahead by up to 6 days | Nothing valid is removed and no limit is lifted; used tokens are forgotten earlier by the same time |
| Ahead by more than 6 days | Emails and wrong attempts that still count for 24 hours can be removed: **limits are lifted early** |
| Ahead by more than 7 days | Valid codes, and sessions close to their end, can be removed |
| Ahead by more than 37 days | Every session can be removed, and all users are signed out |

Nothing protects against such a jump. **The clocks of the server and of PostgreSQL must be set automatically.** This is a requirement for hosting (OQ-083).

**Passwords while the roles are created.** The script never puts a password into an argument, a message, SQL or a file on the computer, and does not use `PGPASSWORD`:
- PostgreSQL receives only a SCRAM verifier, calculated by the script, so no password can reach its log.
- The administrator connects over the socket inside the container, which needs no password.
- To check that both roles can log in, the passwords go through standard input into a temporary `PGPASSFILE` in the memory of the container, readable only by its owner. It is removed when the check succeeds, fails or is interrupted. Only `SIGKILL`, or stopping the container, prevents this; stopping also discards the memory.
- All of this happens inside the Linux container, so it is the same on Windows and Linux. Tests check it with the real container.

### Losing the database
The server asks the database every five seconds, with a limit of two seconds, and `/ready` reports the latest answer as the check `DATABASE`. The requests to `/ready` themselves never reach the database, because the address is public. Each change is logged once. The check has a [connection of its own](#connections), so busy requests cannot make it fail. The connections come back without a restart.

### Tests
Tests that need PostgreSQL are in `tests/postgres*` and marked `#[ignore = "needs PostgreSQL"]`. `cargo test` therefore runs without a database and lists them as ignored; `npm run db:test` runs exactly these. A missing database is an error there, never a reason to skip.

## Consequences
**Positive**
- A wrong or old database is noticed at the start, not at the first request.
- Several instances can never migrate at the same time.
- A mistake in the application cannot rewrite the ledger, because PostgreSQL refuses it.
- The first portfolio already belongs to a database with a known data mode.

**Negative**
- The server no longer starts without configuration: it needs a database setting, which is a secret and must never be printed in the startup summary.
- Developers must start PostgreSQL and run the migrations before they start the server.
- Database integration tests need PostgreSQL. Unit tests, and tests that use the in-memory fakes, stay independent of it and must run without a database. See [Tests](#tests).
- Two roles mean two sets of credentials, and tests must check the rights of the application role, because a test run as the owner of the tables would not notice a missing restriction.
- A deployment must run the migration command before it starts a new version. The previous version then no longer starts, although one that is already running continues.

## Alternatives considered
- **Start without a database and report "not ready":** hides a wrong configuration. Not chosen.
- **Migrations at startup:** convenient, but it gives the server the right to change the schema and lets instances compete. Not chosen.
- **One role:** simpler, but then only the code keeps the ledger append-only. Not chosen.
- **Store the data mode with the simulator in Phase 5:** portfolios created before would belong to a database without a mode. Not chosen.

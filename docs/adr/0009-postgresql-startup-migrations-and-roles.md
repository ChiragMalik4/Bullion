# ADR-0009: PostgreSQL startup, migrations and roles

| | |
|---|---|
| **Status** | Accepted by the project owner on 2026-12-27 (P3-D1, P3-D2, P3-D6, P3-D7). Details marked † are Proposed and are settled in the plan of M1 of Phase 3. Nothing described here is built yet. |
| **Date** | 2026-12-27 |
| **Related** | [ADR-0003](0003-postgresql-database.md) · [ADR-0008](0008-unit-of-work-and-account-lock.md) · [ARCHITECTURE §7.3, §7.5](../ARCHITECTURE.md#73-startup-validation) · [DATABASE_DESIGN §7](../DATABASE_DESIGN.md#7-migrations) |

## Context
Phase 3 connects the backend to PostgreSQL for the first time. Until now the server starts without any setting and without a database. Four questions follow: what happens without a database, who changes the schema, which rights the running server has, and how the data-mode policy learns the mode of the stored data before it approves the providers.

## Decision
- **No start without a database (P3-D1).** If PostgreSQL is unavailable at startup, the server reports it and ends with exit code 1. If the database is lost later, the process keeps running, `/health` stays `200`, and `/ready` answers `503` with a failed database check.
- **Migrations are a separate, explicit command (P3-D2).** The server never applies them. It compares the schema with the one it was built for and refuses to start if the schema is outdated. Whether it also refuses a newer schema is open†.
- **Two database roles (P3-D6).** The migration role owns the schema. The application role can neither change the schema nor update or delete ledger entries. The server never receives the credentials of the migration role. The names, the exact rights and how the roles are created for local development and CI are open†.
- **The data mode is stored in Phase 3 (P3-D7).** It is read before the providers are approved and passed to the existing policy, which refuses a different mode ([ARCHITECTURE §7.5](../ARCHITECTURE.md#75-data-mode-policy)). A new database has no mode; it is recorded once, after the policy has accepted the providers†, and never changed.

**Order at startup:** read the settings → connect → check the schema → read the recorded mode → make the adapters → approve them → record the mode if there was none† → open the address. Any failure stops the start before anything is served.

The composition root connects to the database. Provider adapters still perform no I/O in their constructors, and `ApprovedProviders` stays the only way to use them.

## Consequences
**Positive**
- A wrong or old database is noticed at the start, not at the first request.
- Several instances can never migrate at the same time.
- A mistake in the application cannot rewrite the ledger, because PostgreSQL refuses it.
- The first portfolio already belongs to a database with a known data mode.

**Negative**
- The server no longer starts without configuration: it needs a database setting, which is a secret and must never be printed in the startup summary.
- Developers must start PostgreSQL and run the migrations before they start the server.
- Database integration tests need PostgreSQL. Unit tests, and tests that use the in-memory fakes, stay independent of it and must run without a database. How the two groups are run separately is settled in the plan of M1†.
- Two roles mean two sets of credentials, and tests must check the rights of the application role, because a test run as the owner of the tables would not notice a missing restriction.
- A deployment must run the migration command before it starts a new version.

## Alternatives considered
- **Start without a database and report "not ready":** hides a wrong configuration. Not chosen.
- **Migrations at startup:** convenient, but it gives the server the right to change the schema and lets instances compete. Not chosen.
- **One role:** simpler, but then only the code keeps the ledger append-only. Not chosen.
- **Store the data mode with the simulator in Phase 5:** portfolios created before would belong to a database without a mode. Not chosen.

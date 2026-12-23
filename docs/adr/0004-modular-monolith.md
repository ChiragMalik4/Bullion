# ADR-0004: Modular monolith in a monorepo

| | |
|---|---|
| **Status** | Accepted (modular monolith, monorepo and tooling confirmed by the project owner; repository layout and modules confirmed under OQ-060) |
| **Date** | 2026-12-18; tooling confirmed 2026-12-23 |
| **Related** | [ARCHITECTURE §16](../ARCHITECTURE.md#16-repository-layout-confirmed-oq-060) · [ADR-0001](0001-hexagonal-architecture.md) |

## Context
Bullion has several cohesive areas (identity, reference data, market data, trading, accounts, watchlists, simulation) but a single developer, a single database and portfolio-scale load. Order placement needs one ACID transaction across trading and accounts. The in-process market-data hub must share a quote cache with paper execution and portfolio valuation at memory speed.

## Decision
- Deploy the backend as **one process** (a modular monolith) with internal modules: `identity`, `reference_data`, `market_data`, `trading`, `accounts`, `watchlists`, `simulation`.
- Each module owns its tables and exposes application services. Modules interact only through those services (not through each other's repositories or tables); cross-module foreign keys are allowed. Settlement spans `trading` and `accounts`, so an application-level `SettlementService` coordinates it. It is the only component that may write tables of both modules, always in one locked unit of work. `AccountProvider` does not write trades, and `OrderService` does not write the ledger ([ADR-0008](0008-unit-of-work-and-account-lock.md)).
- Use **one monorepo** containing `backend/` (Cargo workspace with six crates), `mobile/` (Expo app), `contracts/` (generated API/WS schemas), `docker/`, `.github/workflows/` and `docs/`, so contract changes and their consumers change in one pull request.
- Manage JavaScript/TypeScript packages with **npm Workspaces** and Rust crates with **Cargo**. The two tools stay side by side; no extra monorepo tool is added.
- Use **Docker** for local infrastructure, especially PostgreSQL, and **GitHub Actions** for automated checks, both from Phase 1. CI grows with the code: Rust checks, type checking, linting, tests, build verification.

## Consequences
**Positive**
- Single deployment, one transaction boundary, no network hops or distributed consistency problems.
- Contract generation and client regeneration happen atomically in one repository.
- Module boundaries keep a later extraction possible (for example a separate market-data service) if it is ever justified.

**Negative**
- Horizontal scaling needs cross-instance WebSocket fan-out (the trigger for Redis, ARCHITECTURE §15).
- Module discipline is enforced by convention and review rather than by process isolation.
- Monorepo CI must be path-aware to avoid running mobile jobs for backend-only changes.

## Alternatives considered
- **Microservices (market-data, trading, accounts, auth):** distributed transactions for order settlement, more infrastructure, more operational cost. Rejected as unjustified.
- **pnpm or yarn workspaces:** faster installs and stricter dependency isolation, but another tool to install; npm comes with Node.js and is enough for one app. Not adopted.
- **Separate repositories for mobile and backend:** contract drift between repositories; harder atomic changes. Rejected.

# ADR-0001: Hexagonal architecture (ports and adapters)

| | |
|---|---|
| **Status** | Accepted (decision and crate layout confirmed by the project owner, OQ-060) |
| **Date** | 2026-12-18; crate layout confirmed 2026-12-23 |
| **Related** | [ARCHITECTURE §4](../ARCHITECTURE.md#4-hexagonal-architecture) · [ADR-0002](0002-provider-abstraction.md) · [ADR-0004](0004-modular-monolith.md) |

## Context
Bullion's core value is a trading domain (orders, ledger, holdings, P&L) that must stay stable while its market-data and execution sources change, from simulated today to possibly licensed providers later. The domain also needs exhaustive, fast and deterministic tests, which is hard if business logic is entangled with HTTP, SQL or vendor SDKs.

## Decision
Structure the backend as a hexagonal architecture with four layers and a composition root:

- **Domain:** pure model and rules; no I/O, async runtime, clock or randomness.
- **Application:** use-case services and port traits; depends only on the domain.
- **Infrastructure:** driven adapters implementing ports (Postgres, simulator, paper execution, virtual account, security primitives).
- **Interface:** driving adapters (Axum HTTP, WebSocket gateway, background jobs).
- **Composition root:** the server binary wires adapters to ports from configuration.

Dependencies point inward only. Services depend on port traits (`Arc<dyn Port>`), never on concrete adapters. Crate boundaries enforce the direction. The six crates are `domain`, `application`, `simulator`, `infrastructure`, `api` (the interface layer) and `server` (the composition root). The simulator is pure and depends only on the domain; adapters in `infrastructure` wrap it. The allowed dependencies are listed in [ARCHITECTURE §16](../ARCHITECTURE.md#16-repository-layout-confirmed-oq-060).

## Consequences
**Positive**
- Providers and persistence can be replaced without touching business logic.
- The domain and application layers can be tested with in-memory fakes and a virtual clock.
- Clear seams for adapter contract tests.
- A recognisable, interview-relevant structure.

**Negative**
- More types and mapping code (canonical model ↔ DB row ↔ API DTO).
- Indirection can feel heavy for simple CRUD (watchlists). Mitigation: simple modules may use thin services, but must still not leak SQL types upward.
- Transactions span ports, which needs an explicit unit-of-work design (ARCHITECTURE §11).

## Alternatives considered
- **Layered MVC / "handlers call SQL":** fastest to start, but couples the domain to Axum and SQLx and makes provider swaps invasive. Rejected.
- **Clean architecture with many fine-grained crates per use case:** more ceremony than a portfolio-scale project needs. Rejected in favour of a layer-per-crate workspace.
